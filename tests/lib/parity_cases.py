# -*- coding: utf-8 -*-
"""parity_cases.py: Python と Rust の同じ関数が同じ答えを出すかの**試験表**（§9.634・計画 docs/RUST_MIGRATION_PLAN.md P1）。

**答えの正は Python**（移し終えるまで、利用者の端末で動いているのは Python のほう）。ここに並べた問いを Python の関数へ
通し、答えを `tests/fixtures/parity/<領域>.json` に書く。Rust（`desktop/core/tests/parity.rs`）は同じ表を読み、
同じ問いに同じ答えを返すかを `cargo test` で見る。網 `test_parity.py` は「表が今の Python の答えと同じか」を見る
（Python を直したのに表が古いと、Rust は古い答えに合わせてしまう）。

問いは**違いが出やすい所**を選ぶ: Python の `str()`（`1.0`・`1e-05`・`True`）、`strip()` の空白（全角・`\\x1c`）、
`\\d` が全角や他の字の数字にも当たること、2桁の年・閏日・14 桁の日時・午前／午後、入れ子の繰り返し、0 で割る・
累乗の行き過ぎ、壊れた条件の行。

使い方:
  python3 tests/lib/parity_cases.py --write   表を作り直す
  python3 tests/lib/parity_cases.py           表の問いの数を出す
"""
import json
import pathlib
import sys

ROOT = pathlib.Path(__file__).resolve().parents[2]
OUT = ROOT / 'tests' / 'fixtures' / 'parity'
sys.path.insert(0, str(ROOT))

import datetime  # noqa: E402

from backend import access_mode, lot_identity  # noqa: E402
from backend import presence  # noqa: E402
from backend import storage_layout  # noqa: E402
from backend import load_factor  # noqa: E402
from backend import schedule_calc  # noqa: E402
from backend.repositories import master_repo  # noqa: E402
from backend import records_plan  # noqa: E402
from backend import datetext, db_access, filter_sql, flags, master_share, path_config, paths, rule_cells, safe_regex, sort_order, textnorm  # noqa: E402
from backend.dashboard import num_expr  # noqa: E402

# ---- 凍結した表（Python の側を消したので、消す前の答えで固定した領域）--------------------------------------------------
# 表は Python が作る（答えの正は Python）が、移し終えて Python の側を消した単位は作り直せない。その表は**そのまま正**として残し、
# Rust だけが合わせ続ける（`test_parity.py` は在ることと中身が空でないことだけ見る）。
FROZEN = {
    'schedule_read': '§9.784: 換算係数（1件ごとの点・要約）・全設備の俯瞰・過去履歴を読む GET 3本（本文ごと）。消す前の routes/schedule.py・routes/schedule_history.py・schedule_history.py・load_factor.points() の答え',
    'operation_read': '§9.783: 操業データ（項目・選択肢・入力フォーム）と帳票ブロック（一覧・見本のロット）を読む GET 5本・見本の値。消す前の routes/masters/operation.py・report_block.py の答え',
    'master_read': '§9.782: 設備・ロール（一覧と Excel の書き出し）・選択肢の親子を読む GET 4本（本文・シートの XML・保存名）。消す前の routes/masters/equipment.py・roll.py・choice_link.py の答え',
    'stop_read': '§9.781: 設備停止・行表示・勤務体系・稼働カレンダーを読む GET 7本（本文ごと）。消す前の routes/schedule.py・masters/stop_detail.py の答え',
    'list_read': '§9.780: 一覧の見せ方とフィルタを読む GET 8本（本文ごと・表の用意と古い表の移し替えを含む）。消す前の routes/masters/columns.py・filters.py の答え',
    'bladeset_read': '§9.779: 刃組の11表を読む側（1画面ぶん・各表の行・判定表・刃セット・色の盤と被り）。消す前の repositories/bladeset_repo.py の答え',
    'tables': '§9.654: 表の名前と列の名前の2つの GET（/api/tables・/api/table-columns）と、設備ごとのファイルの型の読み方。消す前の routes/tables.py・db_access.py の答え',
    'tabledata': '§9.655: 一覧の行を読む側の GET（/api/table/slicer）。消す前の routes/tables.py の答え',
    'tablesort': '§9.659: 一覧の並び順と列ごとの並べ替え（2段引き）・表示ルールの読み出し。消す前の routes/tables.py の答え',
    'tableget': '§9.659: 一覧の行を返す GET /api/table（引数・件数・ページ・並べ替えの失敗・色付け・列の絞り・結合・内訳・鮮度）。消す前の routes/tables.py の答え',
    'xlsxexport': '§9.660: 一覧の Excel 出力 POST /api/table/export-xlsx（シートの XML・書式・保存名の見出し・zip の部品）。消す前の routes/tables.py と werkzeug の答え',
    'mirror': '§9.649: 写しを読む側（台帳・理由の言葉・設定の読み方・元の鮮度）。消す前の backend/db_mirror.py の答え',
    'mirror_copy': '§9.650: 共有からの写し取り（元を見る・書き手の印・写す・検査・世代）の場面。消す前の backend/db_mirror.py の答え',
    'mirror_targets': '§9.662: 写す対象の数え上げ。消す前の backend/db_mirror.py の答え',
    'mirror_state': '§9.663: 写す係の結果の扱いと周回（状態・届かない回数・ログ・待ち）の場面。消す前の backend/db_mirror.py の答え',
    'terminal_write': '§9.665: 端末の控えの書き込み4つの POST（記録を控える・消す・読む・設定を重ねる・名乗りの数え方・本文の読み方）。消す前の terminal_store.py・routes/terminal.py の答え（時刻は NOW で固定）',
    'master_lock': '§9.674: 共有マスタの錠の純粋な判定（期限・自分の錠か・取れるか・書く要求か）。消す前の backend/master_share.py の答え（「マスタを書くか」の問いは Python にも残るので test_mastershare が表に合わせる）',
    'master_sync': '§9.674: 共有マスタの取り込み・送り直しの判定（取り込むか・送り直すか控えか・改訂番号）。消す前の backend/master_share.py の答え',
    'master_cycle': '§9.674: 共有マスタの書込サイクルの30場面（錠・取り込み・送り直し・押し出し・控え）。消す前の backend/master_share.py の答え',
    'presence_write': '§9.676: 在席の書く側の21場面（自分の在席・接続の記録・片付け・切断・記録を消す）。消す前の backend/presence.py の答え（時刻は UTC の固定値）',
    'logs_routes': '§9.648: ログの閲覧の4つの GET（絞り込みの判定 matches・通しの route）。消す前の routes/logs.py の答え',
}

# ---- 問い ---------------------------------------------------------------------------------------------------------
_TEXTS = ['', ' ', None, 'ＡＢＣ　１２３', 'abc', ' Line-1 ', 'ｶﾞｲﾄﾞ', 'Straße', 'ǅ', '①②', 'ﬁ', '　設備Ａ　',
          '\x1c設備\x1f', 'İstanbul', 'ΣΑΣ', 12, 1.5, True]
_FLAGS = [None, '', ' ', '無効', ' 無効 ', '有効', '出さない', 'しない', 'できない', '載せない', 'false', 'False', '0', '1',
          'true', True, False, 0, 1, 2.5, 0.0, '登録しない', 'x']
_DATES = [None, '', '  ', '2026/9/5', '2026-09-28 10:00', '2026.09.28', '2026-09-28T10:00', '2026年9月28日', '2026年 9月 28日 午後',
          '20260928', '20260928 1200', '26/09/28 23:48:54', '2026/02/29', '2024/02/29', '2026/13/01', '２０２６/９/５',
          '２０２６年９月５日', '٢٠٢٦-٠٩-٠٥', 'abc', '2026/9', 20260928, 2026.5, '1899/12/30 8:15:00', '99/1/1']
_TIMES = [None, '', '8:15', '08:15:30', '1899/12/30 8:15:00', '2026-10-01T08:15', '25:00', '8:60', '8:15 PM', '8:15:00.123 am',
          '１２:３０', 'x8:15', '2026/10/02 午後 8:15:00', 815, '8:15:61']
_DT = [None, '', '2026/10/01 8:15:00', '2026-10-01', '2026-10-01T08:15', '20261002201500', 20261002201500, '20261302201500',
       '20261002241500', '2026/10/02 午後 8:15:00', '2026/10/02 8:15:00 PM', '2026/10/02 12:15:00 AM', '2026/10/02 12:15:00 PM',
       '2026/10/02 13:15:00 PM', '2026年10月2日 8:15', '26/10/02 8:15', '2026/10/02 8:15:00.5', '2026/02/30 8:15', 'abc',
       '2026/10/02 25:00', ' 2026/10/01 8:15 ', '2026/10/01 8:15 Amazon', 1.0, True]
_DT_TIME = [('2026/10/01', '8:15'), ('2026/10/01', '1899/12/30 9:30:15'), ('2026/10/01', 'abc'), ('2026/10/01 7:00', '8:15'),
            ('2026年10月1日', '午後 8:15:00'), ('2026/10/01', '8:15 PM'), ('20261001', '8:15'), (None, '8:15')]
_SORT = [None, '', '  ', ' 54', '1e-05', '1.5', '-3', '+2', 'e', '.', '1,000', 'abc', ' abc ', 54, 1.5, '１２', '1.2.3', '1e400',
         '0x10', 'inf', 'nan', '12abc']
_REGEX = ['', None, 'a+', '(a+)+', '(a*)*', r'(\w+\s?)+', '(.*a){12}', '(.*a){1}', '(a|b)+', '(a){2,}', '(a+){0,1}', '(?:a+)+',
          '(?P<n>a+)+', '(?=a+)+', r'\(a+\)+', '[(]a+[)]+', '[]a+]+', '[^]a]+', '((a)+)', '((a)+)+', '(a?)+', '(a+?)+',
          '(a{2})+', '(a{,3})+', '(a{})+', 'x{3}', '(ab)+c', '(a+)b(c+)+', '((?:ab)+)+', '\\']
_EXPR = [('÷1000', [1500, 0, -2.5]), ('×100', [0.25]), ('x*2', [3]), ('(値−10)×2', [12, 10]), ('+5', [1]), ('-3', [10]),
         ('x^2', [-3, 1.5]), ('x^0.5', [-4, 9]), ('2^x', [2000, 3]), ('x/0', [1]), ('1/(x-1)', [1, 2]), ('', [1]),
         ('５＋ｘ', [2]), ('10', [1]), ('x+', [1]), ('(x+1', [1]), ('x)', [1]), ('x a', [1]), ('x**2', [3]), ('xx', [2]),
         ('1.', [0]), ('.5x', [2]), ('-x', [4]), ('--x', [4]), ('x--1', [1]), ('2^3^2', [0]), ('x ÷ 3', [10]),
         ('x×1.5e3', [1]), ('X+1', [1]), ('ｘ+1', [1]), ('x+١', [1]), ('x✕2', [3]), ('x–1', [3]), ('(x)', [7]), ('()', [1])]
_PREFIX = [('source.ロット', 'source.'), ('source.', 'source.'), (' source.a ', 'source.'), ('source.a[1]', 'source.'),
           ('x.a', 'source.'), ('source.' + 'あ' * 73, 'source.'), ('source.' + 'あ' * 74, 'source.'), (None, 'source.')]
_ALLOWED = ['板厚', '材質', '幅']
_CONDS = [
    None, 'x', [],
    [{'field': '板厚', 'op': 'ge', 'value': ' 1.5 '}, {'field': '材質', 'op': 'eq', 'value': 'SUS'}],
    [{'field': '板厚', 'op': 'between', 'value': '1', 'value2': '2'}, {'field': '幅', 'op': 'empty', 'value': 'x'}],
    [{'field': '不明', 'op': 'eq', 'value': '1'}, {'field': '板厚', 'op': 'zz', 'value': '1'}, 'bad',
     {'field': '材質', 'op': 'contains', 'value': None}],
    [{'field': '板厚', 'op': 'eq', 'value': '1', 'or': True}, {'field': '板厚', 'op': 'eq', 'value': '2', 'or': True},
     {'field': '材質', 'op': 'eq', 'value': 'A', 'or': 'yes'}],
    [{'field': ' 板厚 ', 'op': ' regex ', 'value': 'あ' * 130}, {'field': 'source.厚', 'op': 'notEmpty'}],
    [{'field': '板厚', 'op': 'eq', 'value': 5}, {'field': '板厚', 'op': 'lt', 'value': 1.0}, {'field': '板厚', 'op': 'gt', 'value': True}],
]
_COLS = [None, 'x', [], ['板厚', '材質', '板厚', ' 幅 ', '不明', None, 'source.厚'], ['板厚'] * 3 + ['source.c%d' % i for i in range(50)]]


# ---- P1b（§9.635）: 並べ替え・表示の書式・表示ルール・絞り込みの SQL ---------------------------------------------------
_NUMS = [None, '', ' ', '12', ' 12 ', '1,200', '1,2', '12,00', '-1,234.5', '+.5', '.5', '5.', '1e3', 'abc', '１２', '١٢', True, False,
         0, 3, 2.5, '12A', '1,234,567', ',123', '-', '00012']
_DATEKEYS = [None, '', '2026/08/01', '2026-8-1 9:30', '2026.08.01T09:30:15', '20260801', '20260801 0930', '202608010930',
             '20260801T093015', '2026/13/01', '2026/02/31', '2026/08/01 24:00', '２０２６/８/１', '26/08/01', 'x']
_NATURAL = [None, '', 'A2', 'A10', 'ロット3-12', '１２', 'x' + '9' * 25, 0, 12]
_SPECS = [None, '', {}, 'x', '{"buckets":["num","text"]}', {'buckets': ['text', 'num', 'zz', 'num']}, {'on': 'display'},
          {'natural': 1}, {'buckets': 'num'}, {'buckets': {'date': 1, 'empty': 2}}, {'buckets': [None, ' date ']}, [1], 0]
_FMT = [
    ({'kind': 'number'}, ['12', '12.5', '0.0001', '1234567.891', '1,200', '-0', 'x', '', 1e-7, 123456789]),
    ({'kind': 'number', 'decimals': 2}, ['1.005', '2.675', '0.125', '-1.5', '12']),
    ({'kind': 'number', 'decimals': '0'}, ['2.5', '3.5', '-2.5']),
    ({'kind': 'number', 'decimals': 'x'}, ['2.5']),
    ({'kind': 'number', 'decimals': -1}, ['2.5']),
    ({'kind': 'number', 'decimals': 1.9, 'thousands': True, 'prefix': '¥', 'suffix': '円'}, ['1234567.25', '-1234', '999']),
    ({'kind': 'number', 'thousands': True}, ['1234567', '0.00001234', '12345678901']),
    ({'kind': 'datetime'}, ['2026/08/01 09:05', '20260801', '9:05', 'x', '']),
    ({'kind': 'datetime', 'pattern': "yy/M/d (ddd) H:m:s tt 'yyyy'"}, ['2026/08/01 09:05:07', '2026/08/02 15:00']),
    ({'kind': 'datetime', 'pattern': 'yyyy年MM月dd日 dddd hh:mm'}, ['2026/08/03 00:30', '2026/08/03 12:30']),
    ({'kind': 'datetime', 'pattern': 'yyyy HH:mm'}, ['9:05']),
    ({'kind': 'text', 'prefix': '[', 'suffix': ']'}, [' a ', 'b']),
    ({'kind': 'zz'}, ['a']),
    (None, ['a', None, 3]),
]
_ROW = {'厚': '1.5', '幅': '1,200', '名': 'SUS304', '空': '', '日': '2026/08/01'}
_RULE_CONDS = [
    {'left': {'kind': 'self'}, 'op': 'eq', 'right': {'kind': 'value', 'value': '1.50'}},
    {'left': {'kind': 'self'}, 'op': 'ne', 'right': {'kind': 'value', 'value': '1.5'}},
    {'left': {'kind': 'column', 'column': '名'}, 'op': 'contains', 'right': {'kind': 'value', 'value': 'US'}},
    {'left': {'kind': 'column', 'column': '名'}, 'op': 'contains', 'right': {'kind': 'value', 'value': ''}},
    {'left': {'kind': 'column', 'column': '名'}, 'op': 'startsWith', 'right': {'kind': 'value', 'value': 'SUS'}},
    {'left': {'kind': 'column', 'column': '名'}, 'op': 'endsWith', 'right': {'kind': 'value', 'value': '304'}},
    {'left': {'kind': 'column', 'column': '幅'}, 'op': 'gt', 'right': {'kind': 'value', 'value': '999'}},
    {'left': {'kind': 'column', 'column': '空'}, 'op': 'lt', 'right': {'kind': 'value', 'value': '1'}},
    {'left': {'kind': 'column', 'column': '名'}, 'op': 'ge', 'right': {'kind': 'value', 'value': 'SUS'}},
    {'left': {'kind': 'self'}, 'op': 'between', 'right': {'kind': 'value', 'value': '1'}, 'right2': {'kind': 'value', 'value': '2'}},
    {'left': {'kind': 'self'}, 'op': 'le', 'right': {'kind': 'column', 'column': '幅'}},
    {'left': {'kind': 'column', 'column': '空'}, 'op': 'empty'},
    {'left': {'kind': 'column', 'column': '無い'}, 'op': 'notEmpty'},
    {'left': {'kind': 'column', 'column': '名'}, 'op': 'regex', 'right': {'kind': 'value', 'value': r'^SUS\d{3}$'}},
    {'left': {'kind': 'column', 'column': '名'}, 'op': 'regex', 'right': {'kind': 'value', 'value': '(a+)+'}},
    {'left': {'kind': 'column', 'column': '名'}, 'op': 'regex', 'right': {'kind': 'value', 'value': '[unclosed'}},
    {'left': {'kind': 'column', 'column': '名'}, 'op': 'regex', 'right': {'kind': 'value', 'value': '(?i)sus'}},
    {'left': None, 'op': 'eq', 'right': {'kind': 'value', 'value': ''}},
    {'left': {'kind': 'value', 'value': None}, 'op': 'eq', 'right': {'kind': 'value', 'value': None}},
    {'left': {'kind': 'value', 'value': 3}, 'op': 'eq', 'right': {'kind': 'value', 'value': '3.0'}},
    {'left': {'kind': 'self'}, 'op': 'zz'},
]
_GROUP = {'kind': 'group', 'conditions': [_RULE_CONDS[0], dict(_RULE_CONDS[7], join='or')]}
_RULE_ROWS = [
    [{'text': '薄い', 'conditions': [_RULE_CONDS[0]]}, {'text': '既定', 'conditions': []}],
    [{'text': 'x', 'conditions': [_RULE_CONDS[1], dict(_RULE_CONDS[2], join='or')]}],
    [{'text': 'g', 'conditions': [_GROUP, _RULE_CONDS[6]]}, {'text': '', 'conditions': [_RULE_CONDS[5]]}],
    [{'text': 'e', 'conditions': [{'kind': 'group', 'conditions': []}]}],
    [{'text': '=a+1', 'conditions': [_RULE_CONDS[0]]}],
    [{'text': 'f', 'conditions': [{'op': 'formula'}]}],
    [{'text': 'c', 'conditions': [{'left': {'kind': 'calc'}, 'op': 'eq'}]}],
    [{'text': 'n', 'conditions': [_GROUP]}],
]
_SORT_ROWS = [{'id': i, 'v': v, 'w': w} for i, (v, w) in enumerate(
    [('10', 'b'), ('3', 'a'), ('', 'a'), ('A10', 'c'), ('A2', 'b'), ('2026/08/01', 'a'), (None, 'c'), ('3', 'b'), ('1,200', 'a'),
     ('a', 'b'), ('2025-1-1 9:00', 'c'), (' ', 'a')])]
_SORT_KEYS = [
    [{'col': 'v'}], [{'col': 'v', 'dir': 'desc'}], [{'col': 'v', 'spec': {'buckets': ['text', 'num', 'date', 'empty']}}],
    [{'col': 'v', 'dir': 'DESC', 'spec': {'buckets': ['empty', 'num'], 'natural': True}}],
    [{'col': 'w'}, {'col': 'v', 'dir': 'desc'}], [{'col': 'w', 'dir': 'desc', 'spec': {'natural': True}}, {'col': 'v'}], []]
_TABLE_COLS = ['名', '厚', '日', 'a]b']
_FILTERS = [
    None, '', 'x', '{}', [], [{'column': '名', 'op': 'contains', 'value': ' SUS '}],
    [{'column': '名'}, {'column': '無い', 'op': 'eq', 'value': '1'}, {'column': '名', 'op': 'zz', 'value': '1'}, 'bad',
     {'column': ' 厚 ', 'op': ' gte ', 'value': 5}],
    [{'column': '名', 'op': 'in', 'value': ['A', '', 3, None, True]}, {'column': '名', 'op': 'not_in', 'value': ['A', 'B']},
     {'column': '名', 'op': 'not_in', 'value': ['', 'B']}, {'column': '名', 'op': 'not_in', 'value': []}, {'column': '名', 'op': 'in', 'value': '["x"]'},
     {'column': '日', 'op': 'in', 'value': ['2026-08'], 'key': 'month'}, {'column': '日', 'op': 'not_in', 'value': ['2026'], 'key': 'year'},
     {'column': '日', 'op': 'in', 'value': ['2026-08-01'], 'key': 'date'}, {'column': '日', 'op': 'in', 'value': ['x'], 'key': 'week'}],
    [{'column': '名', 'op': 'eq', 'value': 'a'}, {'column': '名', 'op': 'neq', 'value': 'a'}, {'column': '名', 'op': 'starts', 'value': 'a'},
     {'column': '名', 'op': 'ends', 'value': 'a'}, {'column': '名', 'op': 'not_contains', 'value': 'a'}, {'column': '名', 'op': 'empty'},
     {'column': '名', 'op': 'not_empty'}, {'column': '名', 'op': 'starts_any', 'value': 'A,,B'}, {'column': '名', 'op': 'starts_any', 'value': ''},
     {'column': 'a]b', 'op': 'eq', 'value': 'x'}],
    [{'column': '厚', 'op': 'gt', 'value': '1,200'}, {'column': '厚', 'op': 'lte', 'value': 'abc'}, {'column': '厚', 'op': 'lt', 'value': '.5'}],
    [{'column': '日', 'op': 'date_range', 'value': '2026-08-01..2026-08-31'}, {'column': '日', 'op': 'date_range', 'value': '..2026-02-30'},
     {'column': '日', 'op': 'date_range', 'value': 'x'}, {'column': '日', 'op': 'within_days', 'value': '7'},
     {'column': '日', 'op': 'within_weeks', 'value': ' 2.9 '}, {'column': '日', 'op': 'within_months', 'value': '1'},
     {'column': '日', 'op': 'within_months', 'value': '13'}, {'column': '日', 'op': 'within_years', 'value': '-3'},
     {'column': '日', 'op': 'within_days', 'value': 'x'}, {'column': '日', 'op': 'within_days', 'value': '1_0'}],
    [{'column': 'k', 'op': 'tuple_in', 'value': [['A', 1], ['B', None], ['C', True], ['D'], [2.5, 'x'], 'z'], 'columns': ['名', '厚']},
     {'column': 'k', 'op': 'tuple_in', 'value': '[]', 'columns': ['名']}, {'column': 'k', 'op': 'tuple_in', 'value': [], 'columns': ['名', '名']},
     {'column': 'k', 'op': 'tuple_in', 'value': [], 'columns': ['無い']}, {'column': 'k', 'op': 'tuple_in', 'value': 'x', 'columns': ['名']}],
    [{'column': f'c{i}', 'op': 'eq'} for i in range(62)],
]
_TODAYS = ['2026-03-31', '2024-02-29', '2026-01-15']


# ---- P1c（§9.636）: ダッシュボードの式。問いは画面との突き合わせ（test_formulaparity）の例をそのまま使う --------------
def _formula_cases():
    sys.path.insert(0, str(ROOT / 'tests'))
    import test_formulaparity as tf  # 遅延: 式の領域を作るときだけ（corpus と py_answer の答えの形を共有する）
    out = [('answer', [c['expr'], c['row']], tf.py_answer) for c in tf.corpus()]
    # Rust の読み替え（formula.rs の translate・matches）で違いが出やすい形。画面との突き合わせの例には無い
    extra = ["match('a<b', '\\<')", "match('a>b', 'a\\>')", "match('ab', '\\<')", "match('ab', 'b\\>')", "match('a{b', 'a{')", "match('a}b', 'a}')", "match('aaa', 'a{,2}')",
             "match('a&b', '[&]')", "match('a~b', '[~]')", "match('a[b', '[[]')", "match('a-b', '[a-]')", "match('-', '[--z]')",
             "extract('L0123C4', 'C(\\d)', 1.5)", "extract('L0123C4', 'C(\\d)', 0.5)", "regreplace('abxd', 'x*', '-')",
             "regcount('abxd', 'x*')", "regreplace('a1b2', '\\d?', '#')", "match('ab', '\\Bb')", "match('a b', 'a\\b')",
             "regreplace('tab\tx', '\\t', '_')", "match('\x0b', '\\v')", "match('é', '\\w')", "match('٣', '\\d')",
             "extract('x123', '(?<n>\\d+)', 1)", "regreplace('ab', '(?<x>a)', '[$<x>|$<y>]')", "match('A', '\\cA')",
             "match('a', '\\u0061')", "match('a', '\\x61')", "match('\x00', '\\0')", "regreplace('aa', 'a', '$0$10$1')"]
    out += [('answer', [e, {'A': 'x'}], tf.py_answer) for e in extra]
    from backend.dashboard import formula as F
    calc = F.CalcColumns({'区分': "if([板厚(表示)] > 1, '厚', '薄')", '倍': '[重量] * 2', '倍の倍': '[倍] * 2', '重量': '[重量] + 1',
                          '自分': '[自分]', '壊れ': '[A'}, {'板厚': '板厚(表示)'}, ['板厚', '重量'])

    def calc_run(name, vals):
        if calc.broken(name):
            return {'broken': True}
        run, deps = calc.runner(name)
        return {'deps': deps, 'value': run(*vals)}
    out += [('calc_columns', [], lambda: {'calcs': calc.calcs, 'broken': [k for k in calc.compiled if calc.broken(k)]})]
    out += [('calc_run', [n, v], calc_run) for n, v in (('区分', [2]), ('区分', [0.5]), ('倍の倍', [10]), ('倍', [10]), ('自分', []), ('壊れ', []))]
    out += [('sql_value', [v], F.sql_value) for v in (3.0, 2.5, 1e16, -0.0, 'x', None, 9007199254740992.0)]
    out += [('clean_calc', [v], F.clean_calc) for v in (None, '', 'x', '{"formulas": {"a": "[b]+1", "c": " "}, "names": {"b": "B"}, "own": ["a", "z"]}',
                                                         {'formulas': {}}, {'formulas': {'a': 1, ' ': 'x', 'b': 'y' * 2100}}, [1])]
    out += [('check', [e], F.check) for e in ('', '   ', '[A] + 1', 'if([A] > [B], [C], [A])', '[A', 'concat([日本], [A], [日本])')]
    return out


def _today(s):
    return datetime.date.fromisoformat(s)


def _field_ok(field):
    """試験の列の見分け: 決めた列か、`source.`の付いた列（呼ぶ側が渡す`field_ok`の代わり）。"""
    return field in _ALLOWED or rule_cells.prefixed_field(field, 'source.')


def _expr(src, xs):
    fn, msg, text = num_expr.compile_expr(src)
    return [None if fn is None else [fn(x) for x in xs], msg, text]


# ---- P2（§9.647）: 置き場の答え（paths）------------------------------------------------------------------------------
# 環境変数と置き場（アプリの根）を問いの中で決める。根は一時の置き場で、答えの中の根は `<ROOT>` に置き換える。
_PENV = {'WLP_A': '値A', 'WLP_B': 'b b', 'WLP_C': '$WLP_A', 'HOME': '/home/wlp/'}
_PRAW = ['', None, '%WLP_A%/x', '%WLP_A%\\sub', '$WLP_A/x', '${WLP_A}/x', '%WLP_NOPE%/x', '$WLP_NOPE', '${WLP_NOPE}', '${WLP_NOPE',
         '$', '$$', '%', '%%', '100%', '%1%', '%WLP_A', 'a%WLP_A%b%WLP_B%c', '%WLP_C%/y', '$WLP_C', '${}', '$ WLP_A', '$1', '${WLP_A}${WLP_B}',
         'x/$WLP_A.y', '$WLP_A_', '~', '~/x', '~\\x', '~wlp_nouser/x', 'a~/x', '%WLP_A%%WLP_B%', '%wlp_a%', '%%WLP_A%%', 'C:\\Users\\%WLP_A%\\d']
_HEX = lambda t: t.encode('utf-8').hex()  # noqa: E731
_LOCALS = [None, _HEX('{}'), _HEX('{"db_dir": "/data/db"}'), '\ufeff'.encode('utf-8').hex() + _HEX('{"db_dir": "/bom"}'),
           _HEX('{"db_dir": "x",}'), _HEX('[1]'), _HEX(''), _HEX('"x"'), _HEX('null'),
           '{"db_dir": "日本語"}'.encode('cp932').hex(), 'ff fe 00'.replace(' ', ''), '7b2264625f646972223a22'.replace(' ', '') + '82',
           _HEX('{"db_dir": "%WLP_A%/db", "master_db_path": "/m/", "records_db_path": "/r/R.db"}'),
           _HEX('{"master_db_path": "/shared/Master.SQLITE3"}'), _HEX('{"master_db_path": "/shared/dir//x/./y/"}'),
           _HEX('{"master_db_path": 0, "db_dir": ""}'), _HEX('{"master_db_path": 5, "db_dir": true}'), _HEX('{"master_db_path": 1.5}'),
           _HEX('{"master_db_path": "  /pad/  "}'), _HEX('{"master_db_path": "/a.db"}'), _HEX('{"master_db_path": "."}'),
           _HEX('{"db_dir": "./rel/db"}'), _HEX('{"master_db_path": "/x/.sqlite3"}'), _HEX('{"master_db_path": [], "db_dir": null}')]
_SEEDS = [None, _HEX('{}'), _HEX('{"master_db_path": "  /seed/m  ", "master_share_mode": " on "}'), _HEX('{"master_share_mode": ""}'),
          _HEX('{"master_db_path": "   "}'), _HEX('[1]'), _HEX('oops'), '\ufeff'.encode('utf-8').hex() + _HEX('{"master_db_path": "/bom/m"}')]
_PKEYS = ['master_db_path', 'master_share_mode', 'db_dir', 'records_db_path', 'other']
_FILES = [[], ['db/master.sqlite3'], ['Master.sqlite3'], ['data/マスタ.sqlite3', 'マスタデータ.sqlite3'], ['マスタ.sqlite3', 'data/Master.sqlite3']]


def _in_root(local, seed, files, env, fn):
    """一時の置き場を「アプリの根」にして `fn()` を呼ぶ。答えの中の根は `<ROOT>`。環境変数は問いのとおり（決めた名前は後で戻す）。"""
    import os
    import tempfile
    import unittest.mock as mock
    with tempfile.TemporaryDirectory(prefix='wl-parity-') as d:
        root = pathlib.Path(d).resolve()
        (root / 'config').mkdir()
        for name, hexs in (('local.json', local), ('install.json', seed)):
            if hexs is not None:
                (root / 'config' / name).write_bytes(bytes.fromhex(hexs))
        for f in files:
            (root / f).parent.mkdir(parents=True, exist_ok=True)
            (root / f).write_bytes(b'')
        with mock.patch.object(paths, 'APP_ROOT', root), mock.patch.object(paths, '_LEGACY_LOCATIONS', (root / 'data', root)), \
                mock.patch.dict(os.environ, env or {}):
            out = fn()
        return _unroot(out, str(root))


def _unroot(v, root):
    if isinstance(v, str):
        return v.replace(root, '<ROOT>')
    if isinstance(v, (list, tuple)):
        return [_unroot(x, root) for x in v]
    if isinstance(v, dict):
        return {k: _unroot(x, root) for k, x in v.items()}
    return v


def _p_expand(raw, home_less=False):
    import os
    import unittest.mock as mock
    with mock.patch.dict(os.environ, _PENV):
        return paths.expand_path(raw)


def _p_load(local, seed):
    def go():
        c = paths.load_local_config()
        return [c, paths.local_config_error() is not None]
    return _in_root(local, seed, [], None, go)


def _p_setting(local, seed, key):
    return _in_root(local, seed, [], None, lambda: list(paths.setting(key)))


def _p_configured(local, key):
    return _in_root(local, None, [], _PENV, lambda: str(paths.configured_path(key)) if paths.configured_path(key) else None)


def _p_master(local, seed, files):
    return _in_root(local, seed, files, _PENV, lambda: [str(paths.master_db_file()), str(paths.db_dir())])


def _p_resolve(raw, filename):
    r = paths.resolve_db_file(raw, filename)
    return None if r is None else str(r)


# ---- P3 (a)（§9.649）: 作り直せるファイルの置き場（work_dir）と、写しを読む側（db_mirror の台帳・理由の言葉・設定）--------------------
_DBDIRS = [None, '/data/db', '/home/OneDrive/db', '/x/Box/y', '/x/Dropbox/y', '//srv/share/db', '\\\\srv\\share\\db', 'C:\\Users\\a\\OneDrive - 社\\db',
           '/g/Google Drive/x', '/home/GoogleDrive/x', '/x/boxdrive/y', '/x/ICLOUD/y', '/n/Nextcloud/z', '/plain', '/x/boxes/y', '/x/BOX', '///x/y', '']


def _p_workdir(dbdir):
    import pathlib as pl
    import unittest.mock as mock
    local = None if dbdir is None else _HEX(json.dumps({'db_dir': dbdir}, ensure_ascii=False))

    def go():
        with mock.patch.object(paths, 'local_root', lambda: pl.Path('/lr')):
            path, why = paths._decide_work_dir()
        return [str(path), why]
    return _in_root(local, None, [], None, go)


def _p_install(db_dir):
    import unittest.mock as mock
    with mock.patch.object(paths, 'db_dir', lambda: db_dir):
        return paths._install_id()


# ---- P3 手順 B の3つ目（§9.652）: マスタ DB を読む側 ---------------------------------------------------------------------
_PC_SPECS = [{'file': False}, {'file': True, 'table': False}, {'garbage': True}, {'file': True, 'table': True, 'rows': []},
             {'rows': [['db_mirror_enabled', 'off'], ['db_mirror_interval_sec', '30']]},
             {'rows': [['a', ''], ['b', None], ['', 'x'], [None, 'y'], ['c', ' z ']]},
             {'rows': [['n', 5], ['f', 1.5], ['g', 1e20], ['h', 0], ['i', -0.0], [7, 'seven'], [0, 'zero']]},
             {'rows': [['dup', '1'], ['dup', '2']]}, {'rows': [['日本語', '値 あ']]}, {'rows': [['q', "it's"]]}]


def _m_pathconfig(spec):
    """`path_config.read(path)`。一時のマスタ DB を spec どおりに作って読ませる。"""
    import sqlite3
    import tempfile
    with tempfile.TemporaryDirectory(prefix='wl-parity-') as d:
        p = pathlib.Path(d) / 'm.sqlite3'
        if spec.get('garbage'):
            p.write_bytes(b'not a database at all')
        elif spec.get('file', True):
            c = sqlite3.connect(p)
            if spec.get('table', True):
                c.execute('CREATE TABLE [パス設定マスタ] ([設定キー] TEXT, [設定値] TEXT)')
                c.executemany('INSERT INTO [パス設定マスタ] VALUES (?,?)', spec.get('rows') or [])
            else:
                c.execute('CREATE TABLE [別の表] (x TEXT)')
            c.commit()
            c.close()
        return path_config.read(p)


_MASTER_MODES = [None, 'on', 'off', 'auto', 'ON', ' On ', 'x', '', 'OFF\u3000']
_MASTER_PATHS = ['/data/db/master.sqlite3', '//srv/share/m.sqlite3', '/x/Box/y/m.sqlite3', '/home/OneDrive/m.sqlite3', 'C:\\Users\\a\\OneDrive\\m',
                 '\\\\srv\\s\\m', '/g/Google Drive/m', 'rel/m.sqlite3', '/plain/boxes/m']


def _m_sharewanted(mode, master):
    import unittest.mock as mock
    local = None if mode is None else _HEX(json.dumps({'master_share_mode': mode}, ensure_ascii=False))

    def go():
        with mock.patch.object(paths, 'work_dir', lambda: pathlib.Path('/w')):
            return master_share._mirror_of(pathlib.Path(master)) is not None
    return _in_root(local, None, [], None, go)


# ---- P3 手順 B の4a（§9.653）: データソース（`DBS`）を読む側 ----------------------------------------------------------
_DS_BASE = [1, 'K1', 'ラベル', 'K1.RNE', '仕掛', 'k1.sqlite3', 'K1.sqlite3', '仕掛', 10, 1]
_DS_SPECS = [
    {'cols': 'none'}, {'cols': 'full', 'rows': []},
    {'cols': 'full', 'rows': [_DS_BASE + ['仕掛', '', None, '', ''], [2, 'K2', '', '', '', '', '', '', 5, 1, '品質', 'share', 0, 'a,b', '実績_{設備}.sqlite3']]},
    {'cols': 'old', 'rows': [_DS_BASE, [2, 'K2', None, None, None, None, None, None, None, None]]},
    {'cols': 'full', 'rows': [_DS_BASE + ['作業', 'RNE', 1, '', ''], [3, 'K1', 'dup', '', '', '', '', '', 10, 1, '', '', None, '', '']]},
    {'cols': 'full', 'rows': [[1, ' K ', 'x', '', '', '', '', '', '3', 0, 'zzz', 'bad', 0, '', '{設備}.db'], [2, 'L', 'y', '', '', '', '', '', 2.7, None, '実績', ' Share ', 1, '', 'a_{設備}_{設備}.db']]},
    {'cols': 'full', 'rows': [[1, '', 'blank key', '', '', '', '', '', 1, 1, '', '', None, '', ''], [2, 'M', 'm', '', '', '', '', '', 'x', 1, '', '', None, '', '']]},
    {'cols': 'full', 'rows': [[1, 'N', 'n', '', '', '', '', '', 1, '0', '仕掛', '', 0, '', ''], [2, 'O', 'o', '', '', '', '', '', 1, 0, 'スケジュール', 'RNE', 0, '', '｛設備｝.SQLite3']]},
    {'cols': 'full', 'rows': [[1, 'P', 'p', '', '', '', '', '', ' 7 ', 1, '', '', None, '', ''], [2, 'Q', 'q', '', '', '', '', '', '1_0', 1, '', '', None, '', '']]},
]


def _m_dsrows(spec, include_disabled):
    import sqlite3
    import tempfile
    with tempfile.TemporaryDirectory(prefix='wl-parity-') as d:
        c = sqlite3.connect(pathlib.Path(d) / 'm.sqlite3')
        names = ['ソースID', 'キー', '表示名', 'RNEファイル', '抽出テーブル', '出力ファイル', '共有パス', '既定テーブル', '表示順', '有効']
        if spec['cols'] != 'none':
            if spec['cols'] == 'full':
                names += ['役割', '読み方', '一覧表示', '突合キー', 'ファイル名の型']
            c.execute('CREATE TABLE [データソースマスタ] (' + ','.join(f'[{n}]' for n in names) + ')')
            c.executemany('INSERT INTO [データソースマスタ] VALUES (' + ','.join('?' * len(names)) + ')', [r[:len(names)] for r in spec['rows']])
        c.commit()
        try:
            return db_access.data_source_rows(c, include_disabled)
        except Exception as e:
            return {'error': type(e).__name__}
        finally:
            c.close()


_DS_ONE = [
    {'key': 'K1', 'output': 'k1.sqlite3', 'share': 'K1.sqlite3', 'mode': ''},
    {'key': 'K1', 'output': 'k1.sqlite3', 'share': 'K1.sqlite3', 'mode': 'rne'},
    {'key': 'K1', 'output': 'k1.sqlite3', 'share': 'K1.sqlite3', 'mode': 'share'},
    {'key': 'K1', 'output': '', 'share': 'K1.sqlite3', 'mode': 'rne'},
    {'key': 'K1', 'output': 'k1.sqlite3', 'share': '', 'mode': 'share'},
    {'key': 'K1', 'output': '', 'share': '', 'mode': ''},
    {'key': 'KEY2', 'output': '/abs/o.sqlite3', 'share': '/abs/s.sqlite3', 'mode': ''},
    {'key': 'KEY2', 'output': 'sub//o.sqlite3', 'share': './s.sqlite3', 'mode': 'rne'},
    {'key': 'ＫＥＹ', 'output': '', 'share': '', 'mode': 'x'},
    {'key': 'K1', 'output': 'o', 'share': 's'},
]
_DS_CFGS = [{}, {'k1_path': ' /x/y.sqlite3 '}, {'key2_path': ''}, {'k1_path': 'rel/o.db'}, {'ｋｅｙ_path': '/z'}, {'k1_path': 5}]


def _m_dspath(entry, cfgmap, local):
    import unittest.mock as mock
    from backend import db_access
    s = dict(entry)
    with mock.patch.object(db_access, 'DB_DIR', pathlib.Path('/db')), mock.patch.object(db_access, 'SIKA_DIR', pathlib.Path('/sika')), \
            mock.patch.object(db_access, 'SIKALOT_SOURCE', 'local' if local else 'network'):
        return [str(db_access._source_path(s, cfgmap)), db_access.source_read_mode(s, cfgmap)]


def _m_dsentry(src):
    import unittest.mock as mock
    with mock.patch.object(db_access, 'DB_DIR', pathlib.Path('/db')), mock.patch.object(db_access, 'SIKA_DIR', pathlib.Path('/sika')), \
            mock.patch.object(db_access, '_PATH_CONFIG', {}), mock.patch.object(db_access, 'SIKALOT_SOURCE', 'network'):
        e = db_access._dbs_entry(src)
    return {k: (str(v) if k == 'path' else v) for k, v in e.items() if k not in ('engine', 'source')}



# ---- P2（§9.648）: ログの閲覧（routes/logs.py の読む4つの GET）---------------------------------------------------------
_H = lambda lv, lg, body, ts='2020-08-12 10:23:45', ms='123': f'{ts},{ms} {lv:<7} [{lg}] {body}'  # noqa: E731
_LOGLINES = [
    [], [''], ['abc'], [_H('INFO', 'app', '本文')], [_H('ERROR', 'app', '失敗'), 'Traceback (most recent call last):', '  File "x"', 'ValueError: x'],
    ['続きの行だけ', _H('WARNING', 'a.b', '待ち 12秒')], [_H('INFO', 'launcher', '--- 起動 ---'), _H('INFO', 'launcher', ' --- 起動 --- ')],
    [_H('CRITICAL', 'x', 'c'), _H('DEBUG', 'x', 'd'), _H('NOTICE', 'x', 'n'), _H('TRACE', 'x', 't')],
    ['2020-08-12 10:23:45,123 info    [app] 小文字は見出しでない', '2020-08-12 10:23:45,123 INFO [app]本文', '2020-08-12 10:23:45,123 INFO    []',
     '2020-08-12 10:23:45,123 INFO    [a[b]c] x', '２０２０-０８-１２ １０:２３:４５,１２３ INFO    [app] 全角の数字'],
    ['2020-08-12 10:23:45,123  INFO   [app]   body  ', '2020-08-12\t10:23:45,123 INFO    [app] tab'],
]
_DIGEST_LINES = [
    _H('WARNING', 'a', '待ち 12秒', ts='2020-08-12 10:00:00'), _H('WARNING', 'a', '待ち 99秒', ts='2020-08-12 10:00:05'),
    _H('WARNING', 'a', '待ち 7秒', ts='2020-08-12 09:00:00'), _H('ERROR', 'a', '落ちた', ts='2020-08-12 10:00:09'), 'Traceback x',
    _H('ERROR', 'b', '落ちた', ts='2020-08-12 10:00:09'), _H('ERROR', 'b', '落ちた 3回目 ٣', ts='2020-08-12 10:00:09'),
    _H('ERROR', 'c', 'x' * 200 + '1', ts='2020-08-12 10:00:10'), _H('ERROR', 'c', 'x' * 200 + '2', ts='2020-08-12 10:00:11'),
    _H('WARNING', 'a', 'abcd1234ef', ts='2020-08-12 11:00:00'), _H('WARNING', 'a', 'abc9', ts='2020-08-12 11:00:01'),
    _H('WARNING', 'a', '12345', ts='2020-08-12 11:00:02'), _H('INFO', 'a', '情報は数えない'), '続きだけ先頭ではない',
    '2020-08-12 10:00:09,123 WARNING [a] ts無しの代わり',
] + [_H('WARNING', 'w', f'種類{i} 値{i}', ts=f'2020-08-12 12:00:{i:02d}') for i in range(20)]
_BIG = [_H('INFO', 'app', 'ふつうの行 ' + 'あ' * 20) + '\n', 40000]
def _content(spec):
    return bytes.fromhex(spec) if isinstance(spec, str) else (spec[0] * spec[1]).encode('utf-8')


def _l_parse(lines, source='app', filename='app.log'):
    from backend.routes import logs
    return logs.parse_records(lines, source, filename)


def _l_digest(lines, top):
    from backend.routes import logs
    return logs.problem_digest(logs.parse_records(lines, 'app', 'app.log'), top)


def _l_tail(content, max_bytes):
    import tempfile
    from backend.routes import logs
    with tempfile.TemporaryDirectory(prefix='wl-parity-') as d:
        p = pathlib.Path(d) / 'x.log'
        p.write_bytes(_content(content))
        lines, size, cut = logs._tail_lines(p, max_bytes)
        return [len(lines), lines[:3], lines[-3:], size, cut]   # 大きなファイルでも表を軽く（件数と先頭・末尾）


# 領域 → [(関数の名前, 引数の並び, Python の答えを出す関数)]
def _li_parse(raw):
    p = lot_identity.parse(raw)
    return [p['keys'], p['pass'], p['isDefault']]


def _li_key(row, raw):
    return lot_identity.key_of(row, lot_identity.parse(raw))


def _li_read(spec):
    """`lot_identity._read()`。一時のマスタ DB（データソースマスタ）を spec どおりに作って読ませる。"""
    import sqlite3
    import tempfile
    from unittest import mock
    with tempfile.TemporaryDirectory(prefix='wl-parity-') as d:
        p = pathlib.Path(d) / 'm.sqlite3'
        if spec.get('garbage'):
            p.write_bytes(b'not a database at all')
        elif spec.get('file', True):
            c = sqlite3.connect(p)
            if spec.get('table', True):
                col = ', [ロット識別JSON]' if spec.get('col', True) else ''
                c.execute(f'CREATE TABLE [データソースマスタ] ([役割] TEXT, [有効] INTEGER{col})')
                for r in spec.get('rows') or []:
                    c.execute(f'INSERT INTO [データソースマスタ] VALUES (?,?{",?" if col else ""})', r if col else r[:2])
            else:
                c.execute('CREATE TABLE [別の表] (x TEXT)')
            c.commit()
            c.close()
        with mock.patch.dict(db_access.DBS, {'MASTER': dict(db_access.DBS['MASTER'], path=p)}):
            lot_identity.forget()
            r = _li_parse_conf(lot_identity._read())
            lot_identity.forget()
            return r


def _li_parse_conf(p):
    return [p['keys'], p['pass'], p['isDefault']]


_LI_RAWS = [None, '', '  ', '{}', '[]', '5', 'null', '{"keys":["ロット番号"]}', '{"keys":["a","b"],"pass":["c","a"]}', '{"keys":[],"pass":["x"]}',
            '{"pass":["x"]}', '{"keys":"abc"}', '{"keys":[1,0,null," ロット ","ａｂ"," "]}', '{"keys":["a","a"," a"]}', '{bad', {'keys': ['鋳造番号'], 'pass': ['終了日']},
            {'keys': None}, 5, [], ['x'], True, '{"keys":["a"],"pass":"x"}', '{"keys":[1.5,true,false]}', '\u3000{"keys":["A"]}\u3000']
_LI_ROWS = [{}, {'ロット番号': 'L001'}, {'ﾛｯﾄ番号': ' l001 '}, {'LTNO': 'ｌ１'}, {'lotNo': 'x1'}, {'ロット番号': '', 'ﾛｯﾄ番号': 'z'}, {'ロット番号': None, 'LTNO': 7},
            {'ロット番号': 1.0}, {'ロット番号': ' '}, {'ロット番号': 'a', '鋳造番号': 'c', '製造材質': 'm'}, {'ロット番号': 'a', 'CYNO': 'ｃ', 'LTA': 'Ｍ'},
            {'ロット番号': 'a', 'castingNo': 'c2'}, {'ロット番号': 'ß'}, {'ロット番号': 'a', '終了日': '2026/9/5'}, {'設備': 'E1', 'ロット番号': 'a'}]
_LI_CONFS = [None, '{"keys":["ロット番号","設備"]}', '{"keys":["ロット番号"],"pass":["終了日"]}', '{"keys":["設備"]}', '{"keys":["ｌｏｔNo"]}']
_LI_READS = [
    {'rows': [['仕掛', 1, '{"keys":["a"],"pass":["b"]}']]}, {'rows': [['仕掛', None, '{"keys":["a"]}']]}, {'rows': [['仕掛', 0, '{"keys":["a"]}']]},
    {'rows': [['品質', 1, '{"keys":["a"]}']]}, {'rows': []}, {'rows': [['仕掛', 1, None]]}, {'rows': [['仕掛', 1, '']]}, {'rows': [['仕掛', 1, '{bad']]},
    {'rows': [['仕掛', 0, '{"keys":["x"]}'], ['仕掛', 1, '{"keys":["y"]}']]}, {'rows': [['仕掛', 1, '{"keys":["x"]}'], ['仕掛', 1, '{"keys":["y"]}']]},
    {'rows': [['仕掛', 1, 5]]}, {'col': False, 'rows': [['仕掛', 1]]}, {'table': False}, {'file': False}, {'garbage': True},
]


def _ts_db(path, db):
    import sqlite3
    c = sqlite3.connect(path)
    for name, t in db.items():
        q = '[' + name + ']'
        c.execute(f'CREATE TABLE {q} (' + ','.join('[' + x + ']' for x in t['cols']) + ')')
        if t['rows']:
            c.executemany(f'INSERT INTO {q} VALUES (' + ','.join('?' * len(t['cols'])) + ')', t['rows'])
    c.commit()
    c.close()


def _ts_master(path, rules):
    import sqlite3
    c = sqlite3.connect(path)
    if rules is not None:
        c.execute('CREATE TABLE [表示ルールマスタ] ([ID] INTEGER PRIMARY KEY AUTOINCREMENT, [ルール名] TEXT, [表示順] INTEGER, [条件JSON] TEXT, [表示値] TEXT, [色] TEXT)')
        for r in rules:
            c.execute('INSERT INTO [表示ルールマスタ] ([ルール名],[表示順],[条件JSON],[表示値],[色]) VALUES (?,?,?,?,?)', r)
    c.commit()
    c.close()


# ---- クエリ結合（§9.658）---------------------------------------------------------------------------------------------
_QJ_BASE = ('結合ID', '結合名', '対象データソース', '対象テーブル', '相手データソース', '相手テーブル', '突合キーJSON', '取り込む列JSON',
            '接頭辞', '複数一致', '表示順', '有効')
_QJ_EXTRA = ('結合方法', '用途', '完了日時列', 'スケジュール除外', '開始日時列', '完了の条件', '持ち帰る値')


def _qj_files(spec, d):
    """spec どおりにデータソースの DB 群とマスタ DB を作り、(DBS の写し, マスタのパス) を返す。"""
    import sqlite3
    dbs = {}
    for key, e in (spec.get('dbs') or {}).items():
        p = d / (key + '.sqlite3')
        if e.get('tables') is not None:
            _ts_db(p, e['tables'])
        dbs[key] = {'label': e.get('label', ''), 'pattern': 'x' if e.get('pattern') else '', 'path': p, 'role': 'readonly',
                    'preferred': e.get('preferred', ''), 'cfgerr': e.get('cfgerr'), 'mirrored': bool(e.get('mirrored')),
                    'readonly': e.get('readonly', True)}
    m = d / 'master.sqlite3'
    c = sqlite3.connect(m)
    ms = spec.get('master')
    if ms is not None and ms.get('table', True):
        extra = _QJ_EXTRA if ms.get('extra', True) else ()
        cols = list(_QJ_BASE) + list(extra)
        c.execute('CREATE TABLE [クエリ結合マスタ] (' + ','.join('[' + x + ']' for x in cols) + ')')
        for r in ms['rows']:
            use = [x for x in cols if x in r]
            c.execute('INSERT INTO [クエリ結合マスタ] (' + ','.join('[' + x + ']' for x in use) + ') VALUES (' + ','.join('?' * len(use)) + ')',
                      [r[x] for x in use])
    c.commit()
    c.close()
    if spec.get('rules') is not None:
        _ts_master(m, spec['rules'])
    return dbs, m


class _qj_ctx:
    """spec どおりの DB 群を作り、`query_join`（と `routes.tables`）が読む `DBS`・`cfg` などを差し替える。"""

    def __init__(self, spec):
        self.spec = spec

    def __enter__(self):
        import contextlib
        import tempfile
        from unittest import mock
        from backend import query_join as Q
        from backend.routes import tables as T
        spec = self.spec
        self.stack = contextlib.ExitStack()
        d = pathlib.Path(self.stack.enter_context(tempfile.TemporaryDirectory(prefix='wl-parity-')))
        dbs, m = _qj_files(spec, d)
        table = {}
        for k, e in dbs.items():
            table[k] = {'label': e['label'], 'pattern': e['pattern'], 'path': e['path'], 'preferred': e['preferred'],
                        'role': 'readonly' if e['readonly'] else ''}
            if e['mirrored']:
                table[k]['mirrored'] = True
        table['MASTER'] = {'path': m, 'label': 'マスタ', 'role': 'master'}

        def fake_cfg(k):
            err = dbs[k]['cfgerr']
            if err == 'copying':
                raise db_access.NotCopiedYet('写し中です')
            if err:
                raise RuntimeError('読めない')
            return table[k]

        def fake_pcv(key, default=None):
            return spec.get('off') if key == Q.BUILTIN_QUALITY_SWITCH_KEY and spec.get('off') is not None else default

        P = self.stack.enter_context
        P(mock.patch.dict(Q.DBS, table, clear=True))
        P(mock.patch.object(Q, 'cfg', fake_cfg))
        P(mock.patch.object(T, 'cfg', fake_cfg))
        P(mock.patch.object(Q, 'WORK_DB_KEY', spec.get('work') or ''))
        P(mock.patch.object(T, 'WORK_DB_KEY', spec.get('work') or ''))
        P(mock.patch.object(Q, 'QUALITY_DB_KEY', spec.get('quality') or ''))
        P(mock.patch.object(Q, 'path_config_value', fake_pcv))
        P(mock.patch.object(lot_identity, 'identity', lambda: lot_identity.parse(spec.get('lotconf'))))
        return Q, m

    def __exit__(self, *a):
        self.stack.close()


def _qj_run(op, spec, *args):
    with _qj_ctx(spec) as (Q, m):
        if op == 'query_joins':
            from backend.repositories import master_repo as mr
            from backend.sqlite_io import connect
            try:
                with connect(m, True) as c:
                    return mr.query_joins(c, include_disabled=bool(args[0]))
            except Exception:
                return {'error': True}
        if op == 'definitions':
            return Q.definitions_for(*args)
        base_key, base_table, cols_, rows, defs = args
        if isinstance(defs, dict):
            defs = Q.definitions_for(*defs['for'])
        cs, out, infos = Q.apply_joins(base_key, base_table, cols_, rows, defs)
        return {'columns': cs, 'rows': out, 'infos': infos, 'summary': Q.summarize(infos), 'defs': defs}


_QJ_L = {'cols': ['ロット番号', '鋳造番号', '製造材質', '設備', '備考'],
         'rows': [['L1', 'C1', 'M1', 'A', 'x1'], ['L2', 'C2', 'M2', 'A', 'x2'], ['L3', 'C3', 'M3', 'B', None], ['ＬＯＴ４', 'C4', 'M4', 'B', 'x4'],
                  ['L5', 'C5', 'M5', 'A', ''], ['L6', 'C6', 'M6', 'C', 'x6'], ['', 'C7', 'M7', 'C', 'x7'], [' L8 ', 'C8', 'M8', 'A', 'x8']]}
_QJ_R = {'cols': ['ロット番号', '鋳造番号', '製造材質', '強度', '硬度', '備考'],
         'rows': [['L1', 'C1', 'M1', 100, 1.5, 'q1'], ['L1', 'C1', 'M1', 101, 2.5, 'q1b'], ['L2', 'C2', 'M2', 200, None, 'q2'],
                  ['ＬＯＴ４', 'C4', 'M4', 400, 4.0, 'q4'], ['L9', 'C9', 'M9', 900, 9.5, 'q9'], ['L8', 'C8', 'M8', 800, 8.5, 'q8'], ['L10', 'C10', 'M10', 1000, 0, 'q10']]}
_QJ_R_ALT = {'cols': ['ﾛｯﾄ番号', 'ﾁｭｳｿﾞｳ番号', 'ﾒｲｿﾞｳ材質', 'val'], 'rows': [['L1', 'C1', 'M1', 'a'], ['L2', 'C2', 'M2', 'b'], ['L7', 'C7', 'M7', 'c']]}
_QJ_DBS = {'W': {'label': '仕掛', 'tables': {'W': _QJ_L, 'Other': {'cols': ['a'], 'rows': [['1']]}}},
           'Q': {'label': '品質', 'preferred': 'Q', 'tables': {'Q': _QJ_R, 'Z': {'cols': ['ロット番号'], 'rows': [['L1']]}}},
           'QA': {'label': '別名の品質', 'tables': {'T0': {'cols': ['x'], 'rows': []}, 'T1': _QJ_R_ALT}},
           'E': {'label': '空の相手', 'tables': {'Q': {'cols': _QJ_R['cols'], 'rows': []}}},
           'N': {'label': '表の無い相手', 'tables': {}}, 'P': {'label': '設備ごと', 'pattern': True, 'tables': {'Q': _QJ_R}},
           'CE': {'label': '読めない相手', 'cfgerr': True, 'tables': {'Q': _QJ_R}}, 'NF': {'label': 'ファイル無し', 'tables': None}}
_QJ_KEY1 = [{'left': 'ロット番号', 'right': 'ロット番号'}]
_QJ_KEY3 = [{'left': 'ロット番号', 'right': 'ロット番号'}, {'left': '鋳造番号', 'right': '鋳造番号'}]


def _qj_def(**kw):
    d = {'id': 1, 'name': '品質', 'left': 'W', 'leftTable': '', 'right': 'Q', 'rightTable': '', 'keys': _QJ_KEY1, 'columns': [], 'prefix': '',
         'multi': 'first', 'kind': 'left', 'purpose': '', 'useInSchedule': True, 'order': 0, 'active': True}
    d.update(kw)
    return d


def _qj_spec(**kw):
    s = {'dbs': _QJ_DBS, 'work': 'W', 'quality': 'Q'}
    s.update(kw)
    return s


def _qj_rows(n=None):
    rows = [dict(zip(_QJ_L['cols'], r)) for r in _QJ_L['rows']]
    return rows if n is None else rows[:n]


def _qj_jrow(i, **kw):
    r = {'結合ID': i, '結合名': '結合%d' % i, '対象データソース': 'W', '対象テーブル': '', '相手データソース': 'Q', '相手テーブル': '',
         '突合キーJSON': json.dumps(_QJ_KEY1, ensure_ascii=False), '取り込む列JSON': '[]', '接頭辞': '', '複数一致': 'first', '表示順': i,
         '有効': 1, '結合方法': '', '用途': '', '完了日時列': '', 'スケジュール除外': 0, '開始日時列': '', '完了の条件': '', '持ち帰る値': ''}
    r.update(kw)
    return r


def _qj_cases():
    out = []
    ap = lambda spec, defs, rows=None, key='W', table='W', cols=None: ('apply', [spec, key, table, cols or list(_QJ_L['cols']), _qj_rows() if rows is None else rows, defs], _qj_ap)
    # 結合の仕方 × 複数一致 × 取り込む列・接頭辞
    for kind in ('left', 'inner', 'right', 'full', 'leftOnly', 'rightOnly', '', 'bogus', None):
        for multi in ('first', 'blank'):
            for extra in ({}, {'columns': ['強度', '備考'], 'prefix': 'Q_'}, {'prefix': 'Q_'}, {'columns': ['強度']}, {'columns': ['無い列']},
                          {'keys': _QJ_KEY3}):
                out.append(ap(_qj_spec(), [_qj_def(kind=kind, multi=multi, **extra)]))
    # ページの一部だけを渡す（相手にしかない行はDBの全体と比べる）
    for kind in ('right', 'full', 'rightOnly'):
        out.append(ap(_qj_spec(), [_qj_def(kind=kind)], rows=_qj_rows(3)))
        out.append(ap(_qj_spec(), [_qj_def(kind=kind)], rows=_qj_rows(3), table=''))
        out.append(ap(_qj_spec(), [_qj_def(kind=kind)], rows=_qj_rows(3), key='CE'))
        out.append(ap(_qj_spec(), [_qj_def(kind=kind)], rows=_qj_rows(3), key='Nope'))
        out.append(ap(_qj_spec(), [_qj_def(kind=kind)], rows=_qj_rows(3), table='無い表'))
        out.append(ap(_qj_spec(), [_qj_def(kind=kind)], rows=[]))
    # 当たらない・空・できない
    for kind in ('left', 'inner', 'right', 'full', 'leftOnly'):
        out.append(ap(_qj_spec(), [_qj_def(kind=kind)], rows=[_qj_rows()[5]]))
        out.append(ap(_qj_spec(), [_qj_def(kind=kind, right='E')]))
        out.append(ap(_qj_spec(), [_qj_def(kind=kind)], rows=[]))
        out.append(ap(_qj_spec(), [_qj_def(kind=kind)], rows=[_qj_rows()[6]]))
    for right in ('N', 'P', 'CE', 'Nope', ''):
        out.append(ap(_qj_spec(), [_qj_def(right=right)]))
    for rt in ('Q', 'Z', '無い表', ' Q '):
        out.append(ap(_qj_spec(), [_qj_def(rightTable=rt)]))
    out.append(ap(_qj_spec(), [_qj_def(keys=[])]))
    out.append(ap(_qj_spec(), [_qj_def(keys=[{'left': '無い列', 'right': 'ロット番号'}])]))
    out.append(ap(_qj_spec(), [_qj_def(keys=[{'left': 'ロット番号', 'right': '無い列'}])]))
    out.append(ap(_qj_spec(), [_qj_def(keys=[{'left': 'ロット番号', 'right': '無い列'}, {'left': 'x', 'right': 'y'}])]))
    out.append(ap(_qj_spec(), [_qj_def(keys=[{'left': 'ﾛｯﾄ番号', 'right': 'ﾛｯﾄ番号'}])]))
    out.append(ap(_qj_spec(), [_qj_def(keys=[{'left': 'ロット番号', 'right': 'ロット番号'}], columns=['ロット番号', '強度'])]))
    out.append(ap(_qj_spec(), [_qj_def(keys=_QJ_KEY1, columns=['ロット番号'])]))
    # 別名で引く既定の結合
    ak = [{'left': 'ロット番号', 'right': 'ロット番号', 'alias': 'lotNo'}, {'left': '鋳造番号', 'right': '鋳造番号', 'alias': 'castingNo'},
          {'left': '製造材質', 'right': '製造材質', 'alias': 'mfgMaterial'}]
    for right in ('QA', 'Q', 'E'):
        for builtin in (True, False):
            out.append(ap(_qj_spec(), [_qj_def(right=right, keys=ak, builtin=builtin, name='品質データ', id=0)]))
    out.append(ap(_qj_spec(), [_qj_def(right='QA', keys=ak[:1], builtin=False, rightTable='T1')]))
    # 2つ以上を重ねる・全く同じ名前の列
    out.append(ap(_qj_spec(), [_qj_def(prefix='A_', columns=['強度']), _qj_def(id=2, name='別', prefix='B_', columns=['硬度'], kind='inner')]))
    out.append(ap(_qj_spec(), [_qj_def(columns=['備考']), _qj_def(id=2, name='別', columns=['備考'], prefix='z')]))
    out.append(ap(_qj_spec(), [_qj_def(kind='right'), _qj_def(id=2, name='別', kind='leftOnly')]))
    out.append(ap(_qj_spec(), []))
    out.append(ap(_qj_spec(), [_qj_def(id=None, name=None, right=None)]))
    # 定義を引いて当てる
    for key, table, bi, sch in (('W', 'W', True, False), ('W', '', True, False), ('W', 'W', False, False), ('W', 'W', True, True), ('Q', 'Q', True, False),
                                ('W', 'Other', True, False)):
        for sp in (_qj_spec(master={'rows': [_qj_jrow(1), _qj_jrow(2, 結合方法='inner', 相手データソース='QA')]}),
                   _qj_spec(master={'rows': []}), _qj_spec(), _qj_spec(off='off'), _qj_spec(off=' OFF '), _qj_spec(off='on'),
                   _qj_spec(work=None), _qj_spec(quality=None)):
            out.append(('apply', [sp, key, table, list(_QJ_L['cols']), _qj_rows(), {'for': [key, table, bi, sch]}], _qj_ap))
    return out


def _qj_ap(spec, *a):
    return _qj_run('apply', spec, *a)


def _qj_defs_cases():
    out = []
    ms = {'rows': [_qj_jrow(1), _qj_jrow(2, 結合ID=2, 対象テーブル='W', 相手データソース='QA'), _qj_jrow(3, 対象テーブル='Other'), _qj_jrow(4, 有効=0),
                   _qj_jrow(5, 用途='完了突合'), _qj_jrow(6, 相手データソース='P'), _qj_jrow(7, スケジュール除外=1), _qj_jrow(8, 対象データソース='Q'),
                   _qj_jrow(9, 相手データソース='Q')]}
    for sp in (_qj_spec(master=ms), _qj_spec(master={'rows': ms['rows'][:1]}), _qj_spec(master={'rows': ms['rows'][3:4]})):
        for key, table, bi, sch in (('W', 'W', True, False), ('W', 'W', False, True), ('W', '', True, True), ('W', 'Other', True, False), ('Q', '', True, False),
                                    ('Nope', '', True, False)):
            out.append(('definitions', [sp, key, table, bi, sch], _qj_defs))
    return out


def _qj_defs(spec, *a):
    return _qj_run('definitions', spec, *a)


def _qj_qj(spec, inc):
    return _qj_run('query_joins', spec, inc)


def _qj_joins_cases():
    out = []
    odd = [_qj_jrow(1, 結合名='  ', 結合方法='x', 用途='y', 複数一致='blank', 接頭辞='あ' * 50, 突合キーJSON='{bad', 取り込む列JSON='[1,"a","a",""," b "]'),
           _qj_jrow(2, 結合ID=None, 結合名=None, 有効=None, 表示順=None, 突合キーJSON=None, 取り込む列JSON=None, スケジュール除外=None),
           _qj_jrow(3, 用途='完了突合', 持ち帰る値='some', 取り込む列JSON='[]', 完了の条件='hit', 完了日時列='終了', 開始日時列='開始'),
           _qj_jrow(4, 用途='完了突合', 持ち帰る値='some', 取り込む列JSON='["a"]'), _qj_jrow(5, 用途='完了突合', 持ち帰る値='bogus', 取り込む列JSON='["a"]'),
           _qj_jrow(6, 用途='完了突合', 持ち帰る値='times', 完了の条件='zz'), _qj_jrow(7, 用途='完了突合', 持ち帰る値='', 取り込む列JSON=''),
           _qj_jrow(8, 突合キーJSON=json.dumps([{'left': 'a', 'right': 'b'}, {'left': 'a', 'right': 'b'}, {'left': '', 'right': 'c'}, 5, {'left': 'x', 'right': 'y'}]
                                              + [{'left': 'k%d' % i, 'right': 'v%d' % i} for i in range(8)])),
           _qj_jrow(9, 有効=0, 表示順=-3), _qj_jrow(10, 表示順='7'), _qj_jrow(11, 表示順=2.7), _qj_jrow(12, 結合方法='rightOnly', 複数一致='blank', スケジュール除外='1')]
    for inc in (False, True):
        out.append(('query_joins', [_qj_spec(master={'rows': odd}), inc], _qj_qj))
        out.append(('query_joins', [_qj_spec(master={'rows': odd, 'extra': False}), inc], _qj_qj))
        out.append(('query_joins', [_qj_spec(master={'rows': [], 'table': True}), inc], _qj_qj))
        out.append(('query_joins', [_qj_spec(master={'rows': [], 'table': False}), inc], _qj_qj))
        out.append(('query_joins', [_qj_spec(), inc], _qj_qj))
        out.append(('query_joins', [_qj_spec(master={'rows': [_qj_jrow(1, 表示順='abc')]}), inc], _qj_qj))
    return out




# ---- 在席の純粋な計算（§9.666）-----------------------------------------------------------------------------------------
_PK = [('u', 'PC1'), ('u', 'a/b'), ('山田', '設備PC'), ('u', 'a.'), ('u', 'a '), ('u', 'a. .'), ('', ''), (None, None), (' u ', ' pc '),
       ('u', 'x<y>z:"w|?*'), ('u', 'a\x01b'), ('u', 'あ' * 130), ('u', 'a' * 119 + '/'), (12, 3.5), ('u', '.'), ('u', ' '), ('a@b', 'c'),
       ('u', '\\x'), ('\x1fu', 'p'), ('ＡＢ', 'ｐｃ'), (True, 0)]
_VK = ['', '2.10.0', '2.9.3', '2.400.0', 'v2.5.1-b3', None, 0, '１２.３', '٢.٣', '1..2', 'abc', '2.5', '2.5.0', '10', '9', '0.0.1',
       '2.556.0', '2.557.0']
_PR = [None, '開発者', 'メンテナンス者', '一般ユーザー', '設備作業者', '']
_PO = [{'key': 'a@u', 'login': 'u', 'pc': 'a', 'at': '2026-10-02T10:00:00', 'since': '2026-10-02T09:00:00', 'version': '2.557.0', 'shell': 'abc1234'},
       {'key': 'b@v', 'login': 'v', 'pc': 'b', 'at': '2026-10-02T11:00:00', 'since': '', 'version': '2.9.0', 'shell': '?'},
       {'key': 'c@v', 'login': 'v', 'pc': 'c', 'at': '2026-10-02T08:00:00', 'version': '', 'shell': ''},
       {'key': 'new@w', 'login': 'w', 'pc': 'new', 'at': '2026-10-02T12:00:00', 'version': '3.0.0'}]
_PH = [{'key': 'a@u', 'login': 'u', 'pc': 'a', 'version': '2.556.0', 'firstAt': '2026-09-01T09:00:00', 'lastAt': '2026-10-02T09:59:00', 'sessionAt': '2026-10-02T09:00:00',
        'sessions': 4, 'totalSec': 1200, 'versions': {'2.556.0': 3}, 'shell': 'old0000'},
       {'key': 'b@v', 'login': 'v', 'pc': 'b', 'version': '2.9.0', 'firstAt': '2026-09-02T09:00:00', 'lastAt': '2026-10-02T10:59:00', 'sessionAt': '', 'sessions': 2,
        'totalSec': 300, 'versions': {}},
       {'key': 'd@u', 'login': 'u', 'pc': 'd', 'version': '', 'firstAt': '', 'lastAt': '2026-10-02T09:59:00', 'sessions': 1, 'totalSec': 10, 'versions': {}},
       {'key': 'e@x', 'login': 'x', 'pc': 'e', 'version': '2.557.0', 'lastAt': '2026-08-01T00:00:00', 'sessions': '3', 'totalSec': 2.9, 'versions': {}, 'extra': [1, 2]}]
_PRL = [{}, {'a@u': '開発者'}, {'a@u': '開発者', 'new@w': '開発者'}, {'b@v': '一般ユーザー', 'd@u': '設備作業者', 'e@x': None}, {'c@v': '', 'a@u': 'メンテナンス者'}]


def _pc_copy(f):
    import copy

    def run(*a):
        return f(*copy.deepcopy(a))
    return run


def _pc_fleet(online, history, mine, roles, my_key, placed):
    return presence.fleet_summary(online, history, mine, roles=roles, my_key=my_key, placed_shell=placed)


def _pc_cases():
    out = [('terminal_key', [lg, pc], presence.terminal_key) for lg, pc in _PK]
    out += [('version_key', [v], presence.version_key) for v in _VK]
    out += [('counts_for_latest', [r], presence.counts_for_latest) for r in _PR]
    terms = [{'key': 'a@u', 'version': '3.0.0'}, {'key': 'b@v', 'version': '2.10.0'}, {'key': 'c', 'version': '2.9'}, {'key': 'd', 'version': ''},
             {'key': 'e', 'version': None}, {'key': 'f', 'version': '2.10'}, {'key': 'g', 'version': '2.10.0'}]
    out += [('latest_version', [terms, r], _pc_copy(presence.latest_version)) for r in _PRL + [None]]
    out += [('latest_version', [[], {}], presence.latest_version), ('latest_version', [None, None], presence.latest_version)]
    for want in ('', None, '2.557.0', '2.9.0', 3):
        for rl in _PRL[:3]:
            out.append(('behind_release', [want, _PO, _PH, rl], _pc_copy(presence.behind_release)))
    out += [('behind_release', ['2.557.0', None, None, None], presence.behind_release)]
    for rl in _PRL:
        for mk, mv in (('a@u', '2.557.0'), ('zz', '1.0.0'), ('', '')):
            for pl in ('', 'abc1234', 'new9999'):
                out.append(('fleet_summary', [_PO, _PH, mv, rl, mk, pl], _pc_copy(_pc_fleet)))
    out += [('fleet_summary', [[], [], '2.557.0', {}, 'me', ''], _pc_copy(_pc_fleet)), ('fleet_summary', [_PO, [], '2.557.0', {}, 'me', 'x'], _pc_copy(_pc_fleet)),
            ('fleet_summary', [[], _PH, '', {}, '', ''], _pc_copy(_pc_fleet))]
    return out


_PF_NOW = '2026-12-08T13:00:45'
_PF_FILES = {
    'a.json': '{"key":"a@u","login":"u","pc":"a","mode":"edit","role":"開発者","view":"list","at":"2026-12-08T13:00:00","since":"2026-12-08T12:00:00","version":"2.5","shell":"abc"}',
    'b.json': '{"login":"v","pc":"b","at":"2026-12-08T13:00:30"}',
    'c.json': '{"key":"c@w","login":"w","pc":"c","at":"2026-12-08 13:00:40.5","since":"x"}',
    'edge.json': '{"key":"","login":null,"pc":3,"at":"2026-12-08T12:59:30","since":5}',
    'late.json': '{"key":"late","at":"2026-12-08T12:59:29"}',
    'future.json': '{"key":"fut","at":"2099-01-01T00:00:00","since":"2099-01-01T00:00:00"}',
    'old.json': '{"key":"old","at":"2026-12-08T12:00:00"}',
    'tz.json': '{"key":"tz","at":"2026-12-08T13:00:30Z"}',
    'noat.json': '{"key":"n"}',
    'numat.json': '{"key":"n2","at":5}',
    'broken.json': '{broken',
    'list.json': '[1,2]',
    'empty.json': '{}',
    'a@u.revoke.json': '{"by":"m","byPc":"p","reason":"r","at":"2026-12-08T12:59:00"}',
    'c@w.revoke.json': '{"by":"m","at":"2026-12-08T12:55:00"}',
    'late.revoke.json': '{"by":"m","at":"2026-12-08T12:50:00"}',
    'history/x@u.json': '{"login":"u","pc":"x","version":"2.5","firstAt":"f","lastAt":"l","sessionAt":"s","sessions":3,"totalSec":99,"versions":{"2.5":"t","2.4":"u"},"shell":"abc"}',
    'history/y.json': '{"key":"yy","sessions":"7","totalSec":12.9,"versions":null}',
    'history/z.json': '{"login":"z"}',
    'history/broken.json': 'not json',
    'history/empty.json': '{}',
}


def _pf_run(files, op, arg):
    """在席の読む側（`entries`・`history_entries`・`revocation`）。一時の置き場へ files を作り、「いま」を固定して読ませる。"""
    import datetime as _dt
    import tempfile

    class _Fixed(_dt.datetime):
        @classmethod
        def now(cls, tz=None):
            return cls.fromisoformat(_PF_NOW)

    with tempfile.TemporaryDirectory(prefix='wl-parity-') as d:
        root = pathlib.Path(d)
        for name, text in files.items():
            (root / name).parent.mkdir(parents=True, exist_ok=True)
            (root / name).write_text(text, encoding='utf-8')
        saved = (presence.presence_dir, presence.datetime)
        presence.presence_dir = lambda: (root, 'local')
        presence.datetime = _Fixed
        try:
            if op == 'entries':
                return presence.entries()
            if op == 'history_entries':
                return presence.history_entries()
            return presence.revocation(arg)
        finally:
            presence.presence_dir, presence.datetime = saved


def _pf_cases():
    out = [('entries', [_PF_FILES, 'entries', None], _pf_run), ('history_entries', [_PF_FILES, 'history_entries', None], _pf_run),
           ('entries', [{}, 'entries', None], _pf_run), ('history_entries', [{}, 'history_entries', None], _pf_run)]
    out += [('revocation', [_PF_FILES, 'revocation', k], _pf_run) for k in ('a@u', 'c@w', 'late', 'zz', '')]
    return out




# ---- 端末のモードと書込ガード（§9.678）--------------------------------------------------------------------------------
def _ag_decision(method, endpoint, bp, mode, revoked, relayed, master_reason, field_ok):
    r = access_mode.write_decision(method, endpoint, bp, lambda: mode, lambda: revoked, lambda: relayed,
                                   lambda: master_reason, lambda: field_ok)
    return [r[0], r[1], r[2]]


def _ag_initial(can_edit, can_schedule):
    return access_mode._initial_mode({'canEdit': can_edit, 'canSchedule': can_schedule})


def _ag_allowed(can_edit, can_schedule):
    return sorted(access_mode._allowed_modes({'canEdit': can_edit, 'canSchedule': can_schedule}))


_AG_REVOKED = [None, {'by': 'boss', 'byPc': 'PC-B', 'reason': '点検', 'remainingSec': 120},
               {'by': '', 'byPc': None, 'reason': '', 'remainingSec': 0}, {'remainingSec': 59}, {'by': 'x', 'byPc': 'y', 'remainingSec': 300}]
_AG_NAMES = [None, '', ' ', 'localhost', ' LocalHost. ', '.', '..a..', 'PC-01', ' pc 01 ', 'None', '(none)', '::1', 'ｐｃ', 'x' * 100, 0, '日本語PC', 'UNKNOWN', 'a\u3000']


def _ag_cases():
    mods = ('edit', 'view', 'schedule', 'bogus')
    eps = sorted(set(access_mode._ENDPOINT_EXTRA_MODES) | set(access_mode._READ_ONLY_POST_ENDPOINTS)
                 | set(access_mode._FIELD_REORDER_ENDPOINTS) | set(access_mode._SELF_LIFECYCLE_ENDPOINTS)
                 | {'masters.unknown_route', 'measurement.save', 'schedule.plan_add', 'presence.disconnect', 'core.x', 'tables.refresh',
                  'logs.clear', 'cleanup.run', 'master_tables.save', 'rne.save', 'path_config.save', 'nobp.fn', 'schedule_start.start'})
    out = []
    for ep in eps:
        bp = ep.split('.')[0] if '.' in ep else None
        for m in mods:
            for mr, fo in ((None, True), ('断り', True), (None, False)):
                out.append(('write_decision', ['POST', ep, bp, m, None, False, mr, fo], _ag_decision))
    for ep in ('masters.stop_rule_save', 'presence.disconnect', 'app_quit', 'shutdown', 'schedule.plan_reorder', 'measurement.save', None):
        bp = ep.split('.')[0] if ep and '.' in ep else None
        for rev in _AG_REVOKED:
            for rl in (False, True):
                out.append(('write_decision', ['POST', ep, bp, 'edit', rev, rl, None, True], _ag_decision))
    out += [('write_decision', [meth, 'masters.stop_rule_save', 'masters', m, rev, False, None, True], _ag_decision)
            for meth in ('GET', 'POST', 'PUT', 'DELETE', 'get') for m in ('edit', 'view') for rev in _AG_REVOKED[:2]]
    out += [('write_decision', ['POST', 'schedule.plan_update', 'schedule', 'edit', None, True, '断り', True], _ag_decision),
            ('write_decision', ['POST', 'x.y', None, 'view', None, False, None, True], _ag_decision),
            ('write_decision', ['POST', None, 'schedule', 'edit', None, False, None, True], _ag_decision),
            ('write_decision', ['POST', None, 'masters', 'edit', None, False, '断り', True], _ag_decision)]
    for ce in (True, False):
        for cs in (True, False):
            out.append(('initial_mode', [ce, cs], _ag_initial))
            out.append(('allowed_modes', [ce, cs], _ag_allowed))
    out += [('usable_pc_name', [v], access_mode._usable_pc_name) for v in _AG_NAMES]
    L = access_mode._PC_NAME_OVERRIDE_LABEL
    for cands in ([], [[L, None], ['a', 'PC-01']], [[L, 'X'], ['a', 'PC-01']], [['a', 'localhost'], ['b', ' pc 01 '], ['c', 'Z']],
                  [['a', ''], ['b', 0], ['c', 'x' * 100]], [['a', None]], [['a', '.'], ['b', '..n..']]):
        out.append(('pick_pc_name', [cands], lambda c: access_mode.pick_pc_name([tuple(x) for x in c])))
    for name in ('', 'PC-01', 'X'):
        for src in ('', L, 'a'):
            for ov in ('', 'PC-01', 'X'):
                out.append(('pc_name_stale', [name, src, ov], lambda n, s_, o: access_mode.pc_name_stale({'name': n, 'source': s_}, o)))
    for vals in ([], [None, '', ' '], [' u ', 'v'], [None, 'ｕ'], [0, 'x'], ['\u3000', 'a'], [' ', '\t', 'q ']):
        out.append(('first_login_id', [vals], access_mode.first_login_id))
    return out


_RL_ROLES = [None, '', 0, '開発者', ' メンテナンス者 ', '一般ユーザー', '設備作業者', 'x', '開発者 一般']
_RL_ACTIONS = ['app:release', 'presence:view', 'presence:disconnect', 'presence:forget', 'role:grant', 'choice:inline-add', 'nothing', '']


def _rl_row(i, login, pc, role):
    r = [None] * 14
    r[0], r[1], r[2], r[11] = i, login, pc, role
    return r


_RL_ROWS = [
    [_rl_row(1, '', '', 'メンテナンス者'), _rl_row(2, 'ｕ', '', '一般ユーザー'), _rl_row(3, '', 'a', '設備作業者'), _rl_row(4, 'u', 'a', '開発者')],
    [_rl_row(5, 'U', 'A', '一般ユーザー'), _rl_row(6, ' u ', ' a ', '開発者')],
    [_rl_row(7, None, None, '開発者')],
    [_rl_row(8, 'u', '', 'x'), _rl_row(9, 'u', 'a', None)],
    [],
]
_RL_WHO = [('u', 'a'), ('U', 'A'), ('ｕ', 'zz'), ('q', 'a'), ('q', 'zz'), (None, None), ('', ''), (' u ', ' a ')]


def _rl_permission_row(rows, login, pc):
    r = master_repo._permission_row(rows, login, pc)
    return None if r is None else r[0]


def _rl_registered(rows, exists, login, pc):
    import unittest.mock as mock
    tabs = {master_repo.ACCESS_PERMISSION_TABLE} if exists else set()
    with mock.patch.object(master_repo, 'tables', lambda c: tabs), mock.patch.object(master_repo, 'access_permission_master_rows', lambda c: rows):
        return master_repo.registered_roles(None, [(login, pc)])[(login, pc)]


def _rl_cases():
    out = [('normalize_role', [v], master_repo.normalize_role) for v in _RL_ROLES]
    out += [('role_rank', [v], master_repo.role_rank) for v in _RL_ROLES]
    out += [('role_can', [r, a, t], master_repo.role_can) for r in _RL_ROLES for a in _RL_ACTIONS for t in (None, '', '開発者', 'メンテナンス者', '一般ユーザー', '設備作業者')]
    out += [('role_capabilities', [r], master_repo.role_capabilities) for r in _RL_ROLES]
    out += [('permission_row', [rows, lg, pc], _rl_permission_row) for rows in _RL_ROWS for lg, pc in _RL_WHO]
    out += [('registered_role', [rows, ex, lg, pc], _rl_registered) for rows in _RL_ROWS for ex in (True, False) for lg, pc in _RL_WHO[:5]]
    return out


_EL_VALUES = [None, '', ' ', '編集可', ' 編集可 ', '閲覧のみ', '部分的編集可', '非表示', '変更不可', '自分の分だけ', 'x', 0, 1, '編集', '非表示 ']
_EL_TARGETS = [None, '', 'list:A', 'report:A', 'report:', 'timeline:X', 'rreport:A', 0]
_EL_KEYS = [None, '', 'pathConfig', ' rawTable ', 'equipment', 'accessPermission', 'cleanup', 'dataSource', 'queryJoin', 'presence', 1]


def _pf_row(i, login, pc, can_edit, sched, field, equip, role, medit, cedit):
    r = [None] * 14
    r[0], r[1], r[2], r[3], r[8], r[9], r[10], r[11], r[12], r[13] = i, login, pc, can_edit, sched, field, equip, role, medit, cedit
    return r


_PF_ROWS = [
    [_pf_row(1, 'u', 'a', 1, 0, 0, '', '開発者', '編集可', '編集可'), _pf_row(2, '', '', 0, 1, 1, ' A,B ', '一般ユーザー', '閲覧のみ', '自分の分だけ')],
    [_pf_row(3, 'u', '', 0, 1, 0, None, '設備作業者', '編集可', 'x'), _pf_row(4, '', 'a', 1, None, 1, '*', 'メンテナンス者', '非表示', '変更不可')],
    [_pf_row(5, 'ｕ', 'ａ', None, 0, 0, '', 'x', None, None), [6, 'q', 'z', 1]],
    [_pf_row(7, '', '', 1, 1, 1, '*', None, '部分的編集可', '編集可')],
    [],
]
_PF_ME = [{'role': r, 'matchedId': m} for r in ('開発者', 'メンテナンス者', '一般ユーザー', '設備作業者') for m in (None, 5)]


def _el_rows_cases():
    out = [('default_permission_flags', [], lambda: master_repo._DEFAULT_PERMISSION_FLAGS)]
    out += [('permission_flags_from_rows', [rows, lg, pc], master_repo.permission_flags_from_rows) for rows in _PF_ROWS + _RL_ROWS for lg, pc in _RL_WHO]
    out += [('has_admin_in_rows', [rows], master_repo.has_admin_in_rows) for rows in _PF_ROWS + _RL_ROWS]
    out += [('identity_covers', [a, b, c, d], master_repo.identity_covers) for a in (None, '', 'u', 'ｕ', ' U ') for b in (None, '', 'a', 'ａ') for c in ('u', 'U', 'q', None) for d in ('a', 'A', 'zz', '')]
    roles = ('開発者', 'メンテナンス者', '一般ユーザー', '設備作業者')
    for me in _PF_ME:
        for ha in (True, False):
            for old, new in [(a, b) for a in roles[:4] for b in roles[:4]] + [('x', '開発者'), (None, '設備作業者')]:
                for rid, rl, rp in ((None, '', ''), (None, 'u', 'a'), (5, 'u', 'a'), ('5', '', ''), (9, 'q', 'z')):
                    out.append(('role_change_decide', [me, ha, 'u', 'a', old, new, rid, rl, rp],
                                lambda m, h, al, ap, o, n, i, l, p: master_repo.role_change_decide(m, lambda: h, al, ap, o, n, i, l, p)))
    return out


def _lf_fit(rows):
    out = load_factor._fit(rows)
    if out:
        out.pop('calculatedAt', None)
        # 鍵の並びは集合（NUMERIC_FACTORS）の巡り方で実行ごとに変わる＝表を毎回同じ字にするため並べ直す
        out = _round_floats(json.loads(json.dumps(out, sort_keys=True)))
    return out


def _round_floats(v, digits=10):
    """小数を有効数字 10 桁へ丸める。Python の版（3.11・3.12・3.13）で`sum`・`statistics`の最後の桁が変わる（3.12 から補正つきの足し算）ので、
    表を版で変えないため。Rust の側は相対 1e-9 で比べる（丸めの誤差は最大 5e-10）。"""
    if isinstance(v, float):
        return float(f'{v:.{digits}g}')
    if isinstance(v, list):
        return [_round_floats(x, digits) for x in v]
    if isinstance(v, dict):
        return {k: _round_floats(x, digits) for k, x in v.items()}
    return v


def _lf_rows(seed, n, numeric_levels=True):
    import random
    rnd = random.Random(seed)
    rows = []
    for _ in range(n):
        basic = {'purposeName': rnd.choice(['A', 'B', ' C ', '', None]),
                 'mfgMaterial': rnd.choice(['M1', 'M2', 'M3']), 'mfgTemper': rnd.choice(['H', 'O', None]),
                 'mfgThickness': rnd.choice([0.5, 0.8, 1.0, 1.2, 2.0, '3', 'x', None, '']) if numeric_levels else rnd.choice([0.5, 1.0]),
                 'mfgWidth': rnd.choice([100, 250, 600, 1000, 1219, 1500, '1250', None]) if numeric_levels else 1000,
                 'mfgLength': rnd.choice([2000, 3000, 5000, 6000, 8000, 10000]),
                 'boxHorizontalCount': rnd.choice([1, 2, 4, 8, 12, 16, 22]), 'boxVerticalCount': rnd.choice([1, 2, 3, None])}
        base = {'A': 40, 'B': 60, ' C ': 90}.get(basic['purposeName'], 50) * (1.3 if basic['mfgMaterial'] == 'M3' else 1.0)
        m = base * rnd.uniform(0.7, 1.4)
        if rnd.random() < 0.04:
            m *= rnd.choice([0.05, 12.0])
        rows.append({'minutes': round(m, 3), 'basic': basic, 'crewSize': rnd.choice([2, 3, '4', None, '', 3])})
    return rows


def _lf_cases():
    lf = load_factor
    out = [('numeric', [v], lf._numeric) for v in (None, '', ' ', '3', ' 3.5 ', 'x', '1e3', 'nan', 'inf', 0, 1.5, True, '１２', '1_0', '--1', [])]
    out += [('fmt_num', [v], lf._fmt_num) for v in (0.0, 1.0, -2.0, 2.5, 1234.5, 0.00012345, 123456789.0, 1e22, 0.1, 99.95, 100.4, 0.5)]
    for vals in ([1, 2, 3, 4], [1, 2, 3, 4, 5], [5, 1, 4, 2, 3, 3, 3], [1] * 10 + [2], list(range(1, 30)), [0.5, 0.8, 1.0, 1.2, 2.0, 2.0], [7.0] * 6 + [8.0, 9.0, 10.0, 11.0]):
        out.append(('compute_bin_boundaries', [vals], lf.compute_bin_boundaries))
    for b in (None, [2.0, 4.0, 6.0], [3.0], [1.5, 1.5], [0.5, 2.25, 100.0]):
        for v in (-1, 0, 1.5, 2.0, 2.5, 4.0, 6.0, 6.5, 100, 1000.25):
            out.append(('bin_label', [v, b], lf.bin_label))
    bm = {'mfgWidth': [100.0, 500.0, 1000.0]}
    for key in lf.FACTOR_KEYS:
        for raw in (None, '', ' ', ' A ', 3, 750, '750', 'x', 0, 1250.5, 99):
            out.append(('level_for', [key, raw, bm], lf.level_for))
    for ms in ([], [10], [10, 10, 10], [10, 11, 12, 13, 400], [5, 6, 7, 8, 9, 10, 0.1], [1, 1, 1, 100], list(_lf_rows(3, 40)[i]['minutes'] for i in range(40))):
        out.append(('outlier_flags', [[{'minutes': m} for m in ms]], lf.outlier_flags))
    import math
    # 境目すれすれ（3×1.4826×MAD の手前と先）。倍率を 1.48 などへ変えると落ちる
    for t in (4.4465, 4.4490, -4.4465, -4.4490):
        ms = [math.exp(x) for x in (-1, -1, 0, 0, 1, 1, t)]
        out.append(('outlier_flags', [[{'minutes': m} for m in ms]], lf.outlier_flags))
        out.append(('fit', [[{'minutes': m, 'basic': {'mfgMaterial': 'M1'}, 'crewSize': 2} for m in ms]], _lf_fit))
    out.append(('fit', [[]], _lf_fit))
    out.append(('fit', [[{'minutes': 30.0, 'basic': {}, 'crewSize': None}]], _lf_fit))
    for seed, n in ((1, 6), (2, 25), (3, 60), (4, 120), (5, 300)):
        out.append(('fit', [_lf_rows(seed, n)], _lf_fit))
    out.append(('fit', [_lf_rows(9, 80, False)], _lf_fit))
    out += _lf_estimate_cases()
    return out


def _lf_estimate(model, std, overrides, detail, crew):
    """作業の見積（§9.696）。モデル・設備の標準時間・係数の上書きは表の値へ差し替える。"""
    import copy
    ov = {(k, l): v for k, l, v in overrides}
    keep = load_factor.get_model, load_factor.read_equipment_standard_minutes, load_factor.resolve_overrides
    load_factor.get_model = lambda eq: copy.deepcopy(model)
    load_factor.read_equipment_standard_minutes = lambda c, eq: std
    load_factor.resolve_overrides = lambda c, eq: dict(ov)
    try:
        return load_factor.estimate_work(1, '設備A', copy.deepcopy(detail), crew_size=crew)
    except (ValueError, TypeError, OverflowError, KeyError):
        return 'Err'
    finally:
        load_factor.get_model, load_factor.read_equipment_standard_minutes, load_factor.resolve_overrides = keep


def _lf_estimate_cases():
    def model(basis='equipment', sigma=0.2, t0=60.0, factors=None, counts=None, mode=None, bounds=None):
        return {'basis': basis, 'T0': t0, 'n': 12, 'sigmaLog': sigma, 'calculatedAt': '2026-12-01T00:00:00', 'crewSizeMode': mode,
                'boundaries': bounds if bounds is not None else {'mfgWidth': [100.0, 500.0], 'mfgThickness': None},
                'factors': factors if factors is not None else {'purposeName': {'A': 1.2, 'B': 0.8, 'Z': 0.0}, 'mfgMaterial': {'M1': 1.5}, 'mfgWidth': {'<100': 0.9}, 'crewSize': {'2': 1.1}},
                'counts': counts if counts is not None else {'purposeName': {'A': 7, 'B': 5}, 'mfgMaterial': {'M1': 12}}}
    detail = {'purposeName': 'A', 'mfgMaterial': 'M1', 'mfgWidth': 50}
    out = []
    models = {'none': None, 'equipment': model(), 'pooled': model('pooled'), 'nosigma': model(sigma=None), 'zerosigma': model(sigma=0.0), 'mode': model(mode='2'),
              'precise': model(sigma=0.123456, t0=61.23456, factors={'purposeName': {'A': 1.23456, 'B': 0.87654}, 'mfgMaterial': {'M1': 1.00049}, 'crewSize': {'2': 1.0005}}),
              'nofactors': model(factors={}, counts={}), 'zero': model(factors={'purposeName': {'A': 0.0}})}
    for mn, m in models.items():
        for std in (None, 45.0, 0.04, 99.95):
            for ov in ([], [['BASE', '', 30.0]], [['purposeName', 'A', 2.0]], [['mfgWidth', '<100', 0.5], ['BASE', '', 10.0]], [['purposeName', 'B', 0.0], ['purposeName', 'A', 1.23456], ['BASE', '', 33.3333]]):
                for dn, d in (('full', detail), ('empty', {}), ('blank', {'purposeName': ' ', 'mfgMaterial': None, 'mfgWidth': 'x'}), ('wide', {'purposeName': 'B', 'mfgWidth': 750, 'mfgThickness': 3.2, 'boxHorizontalCount': 4})):
                    for crew in (None, '', '-', 2, '2', ' 3 '):
                        if not (crew not in (None, 2) and dn != 'full'):
                            out.append(('estimate_work', [m, std, ov, d, crew], _lf_estimate))
    return out


# ---- 予定1本の見積をマスタ DB から引く（§9.706）------------------------------------------------------------------------
_PK_STOP = ('CREATE TABLE [設備停止マスタ] ([停止理由ID] INTEGER PRIMARY KEY AUTOINCREMENT, [設備名] TEXT, [分類] TEXT, [名称] TEXT, [標準所要分] REAL, [色キー] TEXT, [連携機能] TEXT, [表示順] INTEGER, [有効] INTEGER, [登録者ID] TEXT, [更新者ID] TEXT, [登録日時] DATETIME, [更新日時] DATETIME)')


def _pk_call(stops, eqs, ovs, equipment, model, rows):
    """表の値から3つのマスタ（停止・設備・係数の上書き）を持つ作業用 DB を作り、1回の展開と同じく控え（memo）を共有して見積を解く。"""
    import copy
    import sqlite3
    c = sqlite3.connect(':memory:')
    if stops is not None:
        c.execute(_PK_STOP)
        for r in stops:
            c.execute('INSERT INTO [設備停止マスタ] ([設備名],[名称],[標準所要分],[有効]) VALUES (?,?,?,?)', r)
    if eqs is not None:
        c.execute(_SR_EQ_FULL)
        for r in eqs:
            c.execute('INSERT INTO [設備マスタ] ([設備名],[有効],[標準時間分]) VALUES (?,?,?)', r)
    if ovs is not None:
        c.execute(_SR_LFO)
        for r in ovs:
            c.execute('INSERT INTO [負荷率上書きマスタ] ([設備名],[因子],[水準],[係数],[有効]) VALUES (?,?,?,?,?)', r)
    c.commit()
    keep = load_factor.get_model
    load_factor.get_model = lambda eq: copy.deepcopy(model)
    memo = {}
    try:
        return [schedule_calc.resolve_estimate(c, equipment, copy.deepcopy(r), memo=memo) for r in rows]
    except (ValueError, TypeError, OverflowError, KeyError, AttributeError):
        return 'Err'
    finally:
        load_factor.get_model = keep


def _pk_cases():
    def model(basis='equipment', sigma=0.2, t0=60.0):
        return {'basis': basis, 'T0': t0, 'n': 12, 'sigmaLog': sigma, 'calculatedAt': '2026-12-01T00:00:00', 'crewSizeMode': None,
                'boundaries': {'mfgWidth': [100.0, 500.0]},
                'factors': {'purposeName': {'A': 1.2, 'B': 0.8}, 'mfgMaterial': {'M1': 1.5}, 'mfgWidth': {'<100': 0.9}},
                'counts': {'purposeName': {'A': 7, 'B': 5}, 'mfgMaterial': {'M1': 12}}}
    stops = [['設備A', '刃組', 30, 1], ['*', '清掃', 15.5, 1], ['設備B', '点検', 45, 1], ['設備A', '休止', 5, 0], ['設備A', '無値', None, 1], ['設備A', '零', 0, 1], ['設備A', '文字', '12', 1]]
    eqs = {'none': None, 'empty': [], 'std': [['設備A', 1, 45.0]], 'bad': [['設備A', 1, 0]], 'off': [['設備A', 0, 45.0]], 'big': [['設備A', 1, 2000]]}
    ovs = {'none': None, 'empty': [], 'base': [['', 'BASE', '', 30.0, 1]], 'factor': [['設備A', 'purposeName', 'A', 2.0, 1], ['', 'mfgWidth', '<100', 0.5, 1]], 'zero': [['設備A', 'purposeName', 'A', 0, 1]]}
    models = {'none': None, 'equipment': model(), 'pooled': model('pooled'), 'nosigma': model(sigma=None)}
    rows = [{'kind': '作業', 'detail': {'purposeName': 'A', 'mfgMaterial': 'M1', 'mfgWidth': 50}}, {'kind': '作業', 'detail': {}}, {'kind': '作業'},
            {'kind': '設備停止', 'title': '刃組'}, {'kind': '設備停止', 'title': '清掃'}, {'kind': '設備停止', 'title': '休止'}, {'kind': '設備停止', 'title': '無値'},
            {'kind': '設備停止', 'title': '零'}, {'kind': '設備停止', 'title': '無い'}, {'kind': '設備停止', 'title': '刃組'}, {'kind': '設備停止', 'title': ' 刃組 '},
            {'kind': '設備停止', 'title': ''}, {'kind': '設備停止'}, {'kind': 'コメント'}, {'kind': '枠'}, {'kind': '作業', 'estimateMinutes': 15}, {'kind': '作業', 'estimateMinutes': '20'},
            {'kind': '作業', 'detail': {'purposeName': 'B', 'mfgWidth': 750}}]
    out = []
    for mn, m in models.items():
        for en, e in eqs.items():
            for on, o in ovs.items():
                out.append(('resolve', [stops, e, o, '設備A', m, rows], _pk_call))
    out.append(('resolve', [None, None, None, '設備A', model(), rows], _pk_call))
    out.append(('resolve', [stops, eqs['std'], ovs['factor'], '設備B', model(), rows], _pk_call))
    out.append(('resolve', [[['設備A', '文字', 'abc', 1]], None, None, '設備A', None, [{'kind': '設備停止', 'title': '文字'}]], _pk_call))
    for i in range(0, len(rows), 3):
        out.append(('resolve', [stops, eqs['std'], ovs['base'], '設備A', model(), rows[i:i + 3]], _pk_call))
    # 読めない値は Err（作業の見積の上書き・0 の係数＝対数が取れない）
    out.append(('resolve', [stops, None, None, '設備A', model(), [{'kind': '作業', 'estimateMinutes': 'x'}]], _pk_call))
    out.append(('resolve', [stops, None, ovs['zero'], '設備A', model(), [{'kind': '作業', 'detail': {'purposeName': 'A'}}]], _pk_call))
    out.append(('resolve', [stops, None, None, '設備A', None, [{'kind': '作業', 'estimateMinutes': 10}, {'kind': '作業', 'estimateMinutes': 'x'}]], _pk_call))
    # 上書きを引かない道（モデル無し・標準時間あり）では、読めない係数の行があっても Err にしない
    bad = [['設備A', 'purposeName', 'A', 'abc', 1]]
    out.append(('resolve', [stops, None, bad, '設備A', None, [{'kind': '作業', 'detail': {'purposeName': 'A'}}]], _pk_call))
    out.append(('resolve', [stops, eqs['std'], bad, '設備A', model('pooled'), [{'kind': '作業', 'detail': {'purposeName': 'A'}}]], _pk_call))
    out.append(('resolve', [stops, eqs['std'], bad, '設備A', model(), [{'kind': '作業', 'detail': {'purposeName': 'A'}}]], _pk_call))
    return out


# ---- 予定の展開を DB から読んだ材料で行う（§9.707）---------------------------------------------------------------------
_PR_CAL = ('CREATE TABLE [稼働カレンダーマスタ] ([カレンダーID] INTEGER PRIMARY KEY AUTOINCREMENT, [設備名] TEXT, [区分] TEXT, [曜日] INTEGER, [日付] TEXT, [稼働] INTEGER, [開始時刻] TEXT, [終了時刻] TEXT, [表示順] INTEGER, [有効] INTEGER, [登録者ID] TEXT, [更新者ID] TEXT, [登録日時] DATETIME, [更新日時] DATETIME)')
_PR_SHIFT = ['CREATE TABLE [勤務体系マスタ] ([勤務体系ID] INTEGER PRIMARY KEY AUTOINCREMENT, [適用設備] TEXT, [名称] TEXT, [表示順] INTEGER, [有効] INTEGER, [登録者ID] TEXT, [更新者ID] TEXT, [登録日時] DATETIME, [更新日時] DATETIME)',
             'CREATE TABLE [勤務区分マスタ] ([勤務区分ID] INTEGER PRIMARY KEY AUTOINCREMENT, [勤務体系ID] INTEGER, [名称] TEXT, [開始時刻] TEXT, [終了時刻] TEXT, [表示順] INTEGER, [有効] INTEGER, [登録者ID] TEXT, [更新者ID] TEXT, [登録日時] DATETIME, [更新日時] DATETIME, [日付補正] INTEGER)',
             'CREATE TABLE [勤務体系設備マスタ] ([ID] INTEGER PRIMARY KEY AUTOINCREMENT, [勤務体系ID] INTEGER, [設備名] TEXT, [登録者ID] TEXT, [更新者ID] TEXT, [登録日時] DATETIME, [更新日時] DATETIME)']
_PR_PLAN_COLS = ['設備名', '表示順', '種別', 'ロット番号', '検査番号', '鋳造番号', '予定名称', '明細JSON', '見積分', '状態', '親予定ID', '有効', '登録日時', '更新日時', '開始判定JSON']
_PR_CAL_COLS = ['設備名', '区分', '曜日', '日付', '稼働', '開始時刻', '終了時刻', '表示順', '有効']


def _pr_db(spec):
    """`{'ddl': [DDL…], 'tables': [[表, 列…, 行…]…]}` から作業用の SQLite（メモリ）を作る。DDL は呼ぶ両側へ同じ字で渡す。"""
    import sqlite3
    c = sqlite3.connect(':memory:')
    for d in spec['ddl']:
        c.execute(d)
    for table, cols, rows in spec['tables']:
        for r in rows:
            c.execute('INSERT INTO [%s] (%s) VALUES (%s)' % (table, ','.join('[%s]' % x for x in cols), ','.join('?' * len(cols))), r)
    c.commit()
    return c


def _pr_call(shared, master, equipment, now, act_rows, lookups, conf, lf, history, hours, unplanned):
    import copy
    now_dt = datetime.datetime.fromisoformat(now)
    looked = []

    def stub_lookup(detail, entry):
        looked.append(entry['id'])
        return copy.deepcopy(lookups.get(str(entry['id']), _PE_BLANK))

    from backend.repositories import schedule_repo as sr
    c, mc = _pr_db(shared), _pr_db(master)
    keep = (schedule_calc.actual_match.lookup, lot_identity.identity, schedule_calc.load_factor.get_model)
    schedule_calc.actual_match.lookup = stub_lookup
    lot_identity.identity = lambda: lot_identity.parse(conf)
    schedule_calc.load_factor.get_model = lambda eq: copy.deepcopy(lf)
    try:
        res = schedule_calc._expand_plan_with(c, mc, equipment, now_dt, sr.plan_rows(c, equipment), history_hours=hours, include_unplanned=unplanned,
                                              actual_index=schedule_calc._build_actual_index(act_rows), history=history)
    except (ValueError, TypeError, AttributeError, KeyError, IndexError, OverflowError):
        return 'Err'
    finally:
        schedule_calc.actual_match.lookup, lot_identity.identity, schedule_calc.load_factor.get_model = keep
    for e in res['entries']:
        for k in ('manual', 'stopTimesToSave'):
            if isinstance(e.get(k), dict):
                e[k].pop('at', None)
    return [res, looked]


def _pr_cases():
    wt = lambda s, e=None: {'startAt': s, 'endAt': e}  # noqa: E731
    d = json.dumps
    def prow(eq, order, kind, lot, material, state='予定', parent=None, est=None, detail=None, title='題', active=1, flag=None):
        det = {'mfgMaterial': material} if detail is None else detail
        return [eq, order, kind, lot, 'I' + str(lot), 'C' + str(lot), title, d(det, ensure_ascii=False), est, state, parent, active, '2026-12-10 08:00:00', '2026-12-10 08:00:00', flag]
    # 鋳造番号は行ごとに C<ロット>・材質は M<ロット>（実績の `_act_row` はこの鍵で当てる）
    pl = lambda n: prow('設備A', n, '作業', 'L%d' % n, 'M%d' % n)  # noqa: E731
    shared_sets = {
        'plain': [pl(1), pl(2), pl(3)],
        'mixed': [pl(1), prow('設備A', 2, '設備停止', None, 'x', title='刃組', detail={}), prow('設備A', 3, 'コメント', None, 'x', detail={}), prow('設備A', 4, '枠', None, 'x', detail={'frameDate': '2026-12-11'}),
                  prow('設備A', 5, '作業', 'L5', 'M5', est=33), prow('設備A', 6, '作業', 'L6', 'M6', state='完了'), prow('設備A', 7, '設備停止', None, 'x', title='無い停止', detail={}), pl(8)],
        'children': [pl(1), prow('設備A', 1, '作業', 'L1-1', 'M1', parent=1), prow('設備A', 1, '作業', 'L1-2', 'M1', parent=1), pl(4), prow('設備B', 1, '作業', 'LB', 'MB')],
        'started': [prow('設備A', 1, '作業', 'L1', 'M1', state='着手', flag=d({'at': '2026-12-10T08:05:00'})), pl(2), prow('設備A', 3, '設備停止', None, 'x', title='刃組', detail={}, state='着手', flag=d({'at': '2026-12-10T09:00:00'}))],
        'inactive': [pl(1), prow('設備A', 2, '作業', 'L2', 'M2', active=0), pl(3)],
        'empty': [],
    }
    def shared(rows, ddl=True):
        return {'ddl': [_SR_PLAN_FULL] if ddl else [], 'tables': [['作業予定', _PR_PLAN_COLS, rows]] if ddl else []}
    cal_rows = {
        'weekdays': [['設備A', '曜日', k, None, 1, '08:00', '17:00', 0, 1] for k in range(1, 6)],
        'global_night': [['', '曜日', k, None, 1, '22:00', '06:00', 0, 1] for k in range(0, 7)],
        'two_bands': [['設備A', '曜日', k, None, 1, '08:00', '12:00', 0, 1] for k in range(1, 6)] + [['設備A', '曜日', k, None, 1, '13:00', '17:00', 1, 1] for k in range(1, 6)],
        'empty': [],
    }
    shift_tables = [['勤務体系マスタ', ['勤務体系ID', '適用設備', '名称', '表示順', '有効'], [[1, '', '交替', 0, 1]]],
                    ['勤務区分マスタ', ['勤務区分ID', '勤務体系ID', '名称', '開始時刻', '終了時刻', '表示順', '有効', '日付補正'],
                     [[1, 1, '1直', '07:00', '15:00', 0, 1, None], [2, 1, '2直', '15:00', '23:00', 1, 1, 0], [3, 1, '3直', '23:00', '07:00', 2, 1, -1]]],
                    ['勤務体系設備マスタ', ['勤務体系ID', '設備名'], [[1, '設備A']]]]
    stops = [['設備A', '刃組', 30, 1], ['*', '清掃', 15.5, 1]]
    glob_shift_tables = [shift_tables[0], shift_tables[1], ['勤務体系設備マスタ', ['勤務体系ID', '設備名'], []]]

    def master(cal, shifts=True, eq=None, ov=None, stop=True, glob_only=False):
        ddl, tables = [_PR_CAL], [['稼働カレンダーマスタ', _PR_CAL_COLS, cal_rows[cal]]]
        if shifts:
            ddl += _PR_SHIFT
            tables += glob_shift_tables if glob_only else shift_tables
        ddl.append(_PK_STOP)
        tables.append(['設備停止マスタ', ['設備名', '名称', '標準所要分', '有効'], stops if stop else []])
        ddl.append(_SR_EQ_FULL)
        tables.append(['設備マスタ', ['設備名', '有効', '標準時間分', '運用モード'], eq if eq is not None else [['設備A', 1, None, 'strict']]])
        ddl.append(_SR_LFO)
        tables.append(['負荷率上書きマスタ', ['設備名', '因子', '水準', '係数', '有効'], ov or []])
        return {'ddl': ddl, 'tables': tables}
    model = {'basis': 'equipment', 'T0': 60.0, 'n': 12, 'sigmaLog': 0.2, 'calculatedAt': '2026-12-01T00:00:00', 'crewSizeMode': None, 'boundaries': {'mfgWidth': [100.0, 500.0]},
             'factors': {'purposeName': {'A': 1.2}, 'mfgMaterial': {'M1': 1.5, 'M2': 0.8}}, 'counts': {'mfgMaterial': {'M1': 12}}}
    hit = {'missing': False, 'complete': True, 'actual': {'v': 1}, 'startedAt': '2026-12-10T06:00:00', 'finishedAt': '2026-12-10T07:30:00', 'joinName': '突合A', 'finishWhen': 'hit', 'code': 'hit', 'reason': '当たった'}
    lookups = {'none': {}, 'hit': {'1': hit, '2': hit, '3': hit}}
    acts = {'none': [], 'run': [_act_row(1, lot='L1', casting='CL1', material='M1', workTime=wt('2026-12-10T08:00:00'), updated_at='2026-12-10 08:30:00')],
            'mixed': _un_rows() + [_act_row(30, lot='L2', casting='CL2', material='M2', workTime=wt('2026-12-10T06:00:00', '2026-12-10T07:30:00'), status='完了', updated_at='2026-12-10 07:30:00')]}
    conf = {'keys': ['lotNo'], 'pass': []}
    nows = ['2026-12-10T10:23:17', '2026-12-10T08:00:00', '2026-12-10T23:30:00']
    out = []
    k = 0
    for sn, rows in shared_sets.items():
        for cn in cal_rows:
            for variant in range(3):
                k += 1
                now = nows[k % len(nows)]
                hist = [None, 'today', 'h4'][(k + variant) % 3]
                mst = master(cn, shifts=bool(variant != 2), eq=[['設備A', 1, 45.0 if variant == 1 else None, 'strict' if variant != 1 else 'normal']],
                             ov=[['', 'BASE', '', 30.0, 1]] if variant == 1 else None)
                lf = [None, model, dict(model, basis='pooled')][variant]
                out.append(('expand', [shared(rows), mst, '設備A', now, list(acts.values())[k % 3], lookups['hit' if k % 4 == 0 else 'none'], conf, lf, hist, 8.0, k % 5 != 0], _pr_call))
    # 勤務区分が全体の物だけ（設備専用が無い）
    for sn in ('plain', 'mixed', 'started'):
        for hist in (None, 'today'):
            out.append(('expand', [shared(shared_sets[sn]), master('weekdays', glob_only=True), '設備A', nows[0], [], {}, conf, None, hist, 8.0, True], _pr_call))
    # さかのぼりの時間（種類が無いときの道）
    for hours in (0.0, 1.5, 24.0, None):
        out.append(('expand', [shared(shared_sets['plain']), master('weekdays'), '設備A', nows[0], acts['mixed'], {}, conf, None, None, hours, True], _pr_call))
    # 表が無い共有・マスタ・読めない勤務区分
    out.append(('expand', [shared([], False), master('weekdays'), '設備A', nows[0], [], {}, conf, None, None, 8.0, True], _pr_call))
    out.append(('expand', [shared(shared_sets['plain']), {'ddl': [], 'tables': []}, '設備A', nows[0], [], {}, conf, None, None, 8.0, True], _pr_call))
    out.append(('expand', [shared(shared_sets['mixed']), master('weekdays', stop=False), '設備B', nows[1], acts['mixed'], {}, conf, model, 'bad', 8.0, True], _pr_call))
    # 見積が読めない（停止の標準所要分が数でない）
    out.append(('expand', [shared(shared_sets['mixed']), dict(master('weekdays'), tables=[t if t[0] != '設備停止マスタ' else [t[0], t[1], [['設備A', '刃組', 'abc', 1]]] for t in master('weekdays')['tables']]),
                           '設備A', nows[0], [], {}, conf, None, None, 8.0, True], _pr_call))
    return out


# ---- 換算係数のモデルを作る側（§9.708）--------------------------------------------------------------------------------
def _lm_row(minutes, eq='設備A', status='完了', basic=None, crew=2, where='settings', start='2026-12-01T08:00:00', raw=None, **extra):
    """測定バックアップの1行（`payload` は JSON の字）。`raw` を渡すとその字をそのまま使う。"""
    if raw is not None:
        return {'id': 1, 'payload': raw}
    st = datetime.datetime.fromisoformat(start)
    payload = {'status': status, 'workTime': {'startAt': start, 'endAt': (st + datetime.timedelta(minutes=minutes)).isoformat()},
               'basic': dict(basic or {}), 'settings': {'crewSize': crew}}
    if where == 'settings':
        payload['settings']['registeredEquipment'] = eq
    elif where == 'payload':
        payload['registeredEquipment'] = eq
    elif where == 'basic':
        payload['basic']['equipment'] = eq
    payload.update(extra)
    return {'id': 1, 'payload': json.dumps(payload, ensure_ascii=False)}


def _lm_rows(seed, n, eqs):
    import random
    rnd = random.Random(seed ^ 0x5A5A)
    rows = []
    for r in _lf_rows(seed, n):
        day = rnd.randint(1, 28)
        rows.append(_lm_row(r['minutes'], eq=rnd.choice(eqs), basic=r['basic'], crew=r['crewSize'], start='2026-11-%02dT%02d:%02d:00' % (day, rnd.randint(0, 20), rnd.choice([0, 15, 30]))))
    return rows


def _lm_call(fun, rows, equipment):
    import copy
    keep = load_factor.merged_backup_rows
    load_factor.merged_backup_rows = lambda: copy.deepcopy(rows)
    try:
        if fun == 'completed_training_rows':
            out = load_factor.completed_training_rows(equipment)
        else:
            out = load_factor._compute_model(equipment)
            if out:
                out['calculatedAt'] = 'X'
    except (ValueError, TypeError, AttributeError, KeyError, OverflowError):
        return 'Err'
    finally:
        load_factor.merged_backup_rows = keep
    return _round_floats(json.loads(json.dumps(out, sort_keys=True))) if out is not None else None


def _lm_cases():
    out = []
    A, B, C = '設備A', '設備B', ' 設備ｃ '
    own_many = _lm_rows(1, 30, [A])
    mixed = _lm_rows(2, 120, [A, B, C, '設備Ａ', ' 設備a '])
    few_own = _lm_rows(3, 12, [A]) + _lm_rows(4, 60, [B, C])
    others = _lm_rows(5, 50, [B, C])
    boundary = _lm_rows(6, 19, [A]) + _lm_rows(7, 40, [B])
    boundary20 = _lm_rows(8, 20, [A]) + _lm_rows(9, 40, [B])
    one_own = _lm_rows(11, 1, [A]) + _lm_rows(12, 50, [B, C])
    sets = {'one_own': one_own, 'own_many': own_many, 'mixed': mixed, 'few_own': few_own, 'others': others, 'boundary19': boundary, 'boundary20': boundary20, 'empty': [], 'one': _lm_rows(10, 1, [A])}
    for sn, rows in sets.items():
        for eq in (A, '設備Ａ', ' 設備a ', B, '設備Z', '', None):
            out.append(('compute_model', [rows, eq], lambda r, e: _lm_call('compute_model', r, e)))
    edge = [
        _lm_row(30), _lm_row(30, status='測定中'), _lm_row(30, status=None), _lm_row(0), _lm_row(-5), _lm_row(0.001), _lm_row(90, where='payload'), _lm_row(45, where='basic'), _lm_row(45, eq='', where='settings'),
        _lm_row(45, eq=' 設備ａ ', where='settings'), _lm_row(60, eq=5), _lm_row(60, eq=0), _lm_row(60, eq=None), _lm_row(60, basic={'lotNo': 'L1'}), _lm_row(60, lotNo='PL'), _lm_row(60, basic={'lotNo': 0}, lotNo='PL'),
        {'id': 1, 'payload': json.dumps({'status': '完了', 'workTime': {'startAt': '2026-12-01T08:00:00', 'endAt': '2026-12-01T09:00:00'}, 'settings': {'registeredEquipment': '設備A'}, 'registeredEquipment': '設備B'})},
        {'id': 1, 'payload': json.dumps({'status': '完了', 'workTime': {'startAt': '2026-12-01T08:00:00', 'endAt': '2026-12-01T09:00:00'}, 'settings': {'registeredEquipment': '設備A'}, 'basic': {'lotNo': 'BL'}, 'lotNo': 'PL'})},
        {'id': 1, 'payload': json.dumps({'status': '完了', 'workTime': {'startAt': '2026-12-01T08:00:00', 'endAt': '2026-12-01T09:00:00'}, 'settings': {'registeredEquipment': '設備A'}, 'basic': [1]})},
        {'id': 1, 'payload': json.dumps({'status': '完了', 'workTime': {'startAt': '2026-12-01T08:00:00', 'endAt': '2026-12-01T09:00:00'}, 'settings': {'registeredEquipment': '設備A'}, 'basic': 'x'})},
        _lm_row(60, start='2026-12-01T08:00:00.5'), _lm_row(60, start='2026-12-01 08:00:00'), _lm_row(60, start='2026-12-01T08:00:00+09:00'),
        {'id': 1, 'payload': '{'}, {'id': 2, 'payload': ''}, {'id': 3}, {'id': 4, 'payload': None}, {'id': 5, 'payload': 'null'}, {'id': 6, 'payload': '0'}, {'id': 7, 'payload': '{}'}, {'id': 8, 'payload': json.dumps({'status': '完了'})},
        {'id': 9, 'payload': json.dumps({'status': '完了', 'workTime': {'startAt': 'x', 'endAt': 'y'}, 'registeredEquipment': '設備A'})},
        {'id': 10, 'payload': json.dumps({'status': '完了', 'workTime': {'startAt': 5, 'endAt': 9}, 'registeredEquipment': '設備A'})},
        {'id': 11, 'payload': json.dumps({'status': '完了', 'workTime': {'startAt': '2026-12-01T08:00:00', 'endAt': '2026-12-01T08:00:00'}, 'registeredEquipment': '設備A'})},
        {'id': 12, 'payload': json.dumps({'status': '完了', 'workTime': {'startAt': '2026-12-01T09:00:00', 'endAt': '2026-12-01T08:00:00'}, 'registeredEquipment': '設備A'})},
        {'id': 13, 'payload': json.dumps({'status': '完了', 'workTime': [], 'registeredEquipment': '設備A'})},
        {'id': 14, 'payload': json.dumps({'status': '完了', 'workTime': {'startAt': '2026-12-01T08:00:00', 'endAt': ''}, 'registeredEquipment': '設備A'})},
        {'id': 15, 'payload': json.dumps({'status': '完了', 'workTime': {'startAt': '2026-12-01T08:00:00Z', 'endAt': '2026-12-01T10:30:00+09:00'}, 'registeredEquipment': '設備A'})},
        {'id': 16, 'payload': json.dumps({'status': '完了', 'workTime': {'startAt': '2026-12-01T08:00:00+09:00', 'endAt': '2026-12-01T09:30:00+09:00'}, 'settings': {'registeredEquipment': '設備A', 'crewSize': '3'}, 'basic': {'mfgMaterial': 'M1'}})},
        {'id': 17, 'payload': json.dumps({'status': '完了', 'workTime': {'startAt': '2026-12-01T08:00:00', 'endAt': '2026-12-01T09:00:00'}, 'basic': [], 'registeredEquipment': '設備A'})},
    ]
    for i, r in enumerate(edge):
        for eq in (A, None):
            out.append(('completed_training_rows', [[r], eq], lambda rr, e: _lm_call('completed_training_rows', rr, e)))
    out.append(('completed_training_rows', [edge, A], lambda rr, e: _lm_call('completed_training_rows', rr, e)))
    out.append(('completed_training_rows', [edge, None], lambda rr, e: _lm_call('completed_training_rows', rr, e)))
    # 型の悪い物（辞書でない設定・基本）や、時差が混ざる記録は例外（Err）
    bad = [{'id': 1, 'payload': json.dumps({'status': '完了', 'workTime': {'startAt': '2026-12-01T08:00:00', 'endAt': '2026-12-01T09:00:00+09:00'}, 'registeredEquipment': '設備A'})},
           {'id': 2, 'payload': json.dumps({'status': '完了', 'workTime': {'startAt': '2026-12-01T08:00:00', 'endAt': '2026-12-01T09:00:00'}, 'settings': [1], 'registeredEquipment': '設備A'})},
           {'id': 3, 'payload': json.dumps({'status': '完了', 'workTime': 'x'})}, {'id': 4, 'payload': '[1]'}, {'id': 5, 'payload': '"s"'}, {'id': 6, 'payload': '5'}, {'id': 7, 'payload': 'true'}]
    for r in bad:
        out.append(('completed_training_rows', [[r], A], lambda rr, e: _lm_call('completed_training_rows', rr, e)))
    out.append(('compute_model', [edge + own_many, A], lambda r, e: _lm_call('compute_model', r, e)))
    return out


# ---- 作業カレンダー（§9.684）-------------------------------------------------------------------------------------------
def _cal_row(kind, wd=None, day=None, work=1, start='08:00', end='17:00', eq='設備A'):
    return [1, eq, kind, wd, day, work, start, end, 0, 1]


def _cal_sets():
    """稼働カレンダーの行の組（設備別・全体）。優先順位（特異日 > 設備別の曜日 > 全体の曜日）と休業・夜間またぎ・24時終わりを含む。"""
    w = _cal_row
    weekdays = [w('曜日', d) for d in range(1, 6)]
    return {
        'empty': ([], []),
        'spec_weekdays': (weekdays, []),
        'glob_weekdays': ([], [w('曜日', d, eq='') for d in range(0, 7)]),
        'spec_over_glob': ([w('曜日', 1, start='09:00', end='12:00')], [w('曜日', d, eq='') for d in range(0, 7)]),
        'dated': (weekdays + [w('特異日', None, '2026-12-14', start='10:00', end='11:30'), w('特異日', None, '2026-12-15', work=0)], []),
        'glob_dated': ([w('曜日', 2)], [w('特異日', None, '2026-12-16', start='06:00', end='07:00', eq='')]),
        'night': ([w('曜日', d, start='22:00', end='06:00') for d in range(0, 7)], []),
        'twenty_four': ([w('曜日', d, start='00:00', end='24:00') for d in range(0, 7)], []),
        'two_bands': ([w('曜日', d, start='08:00', end='12:00') for d in range(1, 6)] + [w('曜日', d, start='13:00', end='17:00') for d in range(1, 6)], []),
        'touching': ([w('曜日', d, start='08:00', end='12:00') for d in range(1, 6)] + [w('曜日', d, start='12:00', end='17:00') for d in range(1, 6)], []),
        'null_work': ([[1, '設備A', '曜日', 1, None, None, '08:00', '17:00', 0, 1], [2, '設備A', '曜日', 2, None, 0, '08:00', '17:00', 0, 1]], []),
        'all_off': ([w('曜日', d, work=0) for d in range(0, 7)], []),
        'over_24': ([w('曜日', 1, start='20:00', end='26:30')], []),
        'monday_only': ([w('曜日', 1)], []),
    }


_CAL_DATES = ['2026-12-06', '2026-12-07', '2026-12-10', '2026-12-13', '2026-12-14', '2026-12-15', '2026-12-16', '2026-12-31', '2027-01-01', '2028-02-29', '2026-02-28']


def _cal_dt(v):
    return None if v is None else datetime.datetime.fromisoformat(v)


def _cal_iso(v):
    return None if v is None else v.isoformat()


def _cal_slots(spec, glob, d):
    return [list(x) for x in schedule_calc.working_slots_for_date(spec, glob, datetime.date.fromisoformat(d))]


def _cal_abs(spec, glob, d):
    return [[_cal_iso(a), _cal_iso(b)] for a, b in schedule_calc.slots_for_date_abs(spec, glob, datetime.date.fromisoformat(d))]


def _cal_build(spec, glob, d, horizon):
    return [[_cal_iso(a), _cal_iso(b)] for a, b in schedule_calc.build_slot_timeline(spec, glob, datetime.date.fromisoformat(d), horizon)]


def _cal_shift(spec, glob, dt):
    return list(schedule_calc.resolve_shift_info(spec, glob, _cal_dt(dt)))


def _cal_frame(detail, spec, glob):
    t, why = schedule_calc.frame_target(detail, spec, glob)
    return [_cal_iso(t), why]


def _cal_snap(spec, glob, d, horizon, cap, cursor):
    tl = schedule_calc.SlotTimeline(spec, glob, datetime.date.fromisoformat(d), horizon, cap)
    cur, waited = schedule_calc.snap_to_working(_cal_dt(cursor), tl)
    return [_cal_iso(cur), waited, tl.grown, tl.days]


def _cal_consume(spec, glob, d, horizon, cap, cursor, minutes):
    tl = schedule_calc.SlotTimeline(spec, glob, datetime.date.fromisoformat(d), horizon, cap)
    cur, spans, cut = schedule_calc.consume_minutes(_cal_dt(cursor), minutes, tl)
    return [_cal_iso(cur), spans, cut, tl.grown, tl.days]


def _cal_cases():
    sets = _cal_sets()
    out = []
    for name, (sp, gl) in sets.items():
        for d in _CAL_DATES:
            out.append(('working_slots_for_date', [sp, gl, d], _cal_slots))
            out.append(('slots_for_date_abs', [sp, gl, d], _cal_abs))
        out.append(('build_slot_timeline', [sp, gl, '2026-12-10', 6], _cal_build))
        out.append(('build_slot_timeline', [sp, gl, '2026-12-31', 3], _cal_build))
    # 勤務形態（開始・終了・日付補正）。3直は日またぎで、補正は「またいだ後」にだけ当たる
    shifts = [[1, '', '1直', '07:00', '15:00', 0, 1, 0], [2, '', '2直', '15:00', '23:00', 1, 1, 0], [3, '', '3直', '23:00', '07:00', 2, 1, -1]]
    shifts_none = [[1, '', '3直', '23:00', '07:00', 2, 1, None]]
    shifts_off = [[1, '', '夜', '22:00', '06:00', 0, 1, 1], [2, '', '昼', '06:00', '22:00', 1, 1, '0']]
    spec_shifts = [[9, '設備A', '特直', '09:00', '10:00', 0, 1, 0]]
    short = [[1, '', '短', '08:00', '08:00', 0, 1, -2]]
    for rows_sp, rows_gl in (([], shifts), ([], shifts_none), ([], shifts_off), (spec_shifts, shifts), ([], []), ([], short)):
        for t in ('2026-12-10T00:00:00', '2026-12-10T06:59:59', '2026-12-10T07:00:00', '2026-12-10T14:59:00', '2026-12-10T15:00:00',
                  '2026-12-10T22:59:00', '2026-12-10T23:00:00', '2026-12-10T23:59:59', '2026-12-10T09:30:00', '2026-12-10T08:00:00', '2026-12-10T05:00:00'):
            out.append(('resolve_shift_info', [rows_sp, rows_gl, t], _cal_shift))
    out.append(('resolve_shift_info', [[], shifts, None], _cal_shift))
    # 枠（空の日付・直）
    for detail in ({'frameDate': '2026-12-10'}, {'frameDate': '2026-12-10', 'frameShift': '2直'}, {'frameDate': '2026-12-10', 'frameShift': ' 3直 '},
                   {'frameDate': '2026-12-10', 'frameShift': 'ない直'}, {}, {'frameDate': ''}, {'frameDate': '  '}, {'frameDate': '2026/12/10'},
                   {'frameDate': 'abc'}, {'frameDate': '2026-13-01'}, {'frameDate': '2026-02-30'}, {'frameDate': '2028-02-29', 'frameShift': '1直'},
                   {'frameDate': '2026-1-5'}, {'frameDate': None, 'frameShift': '1直'}, None, {'frameDate': ' 2026-12-10 ', 'frameShift': ''}):
        for sp, gl in (([], shifts), (spec_shifts, shifts), ([], [])):
            out.append(('frame_target', [detail or {}, sp, gl], _cal_frame))
    # 切り上げ（5分刻み・秒つき・ちょうど）
    for t in ('2026-12-10T08:00:00', '2026-12-10T08:00:01', '2026-12-10T08:03:00', '2026-12-10T08:04:59', '2026-12-10T08:05:00', '2026-12-10T08:59:30',
              '2026-12-10T23:58:00', '2026-12-31T23:56:00'):
        for m in (5, 1, 15, 7, 0, -3, 60):
            out.append(('round_up', [t, m], lambda t, m: _cal_iso(schedule_calc._round_up(_cal_dt(t), m))))
    # 時刻の繰り上げ・消費（足りなくなったら伸びる・上限で打ち切る）
    cursors = ['2026-12-10T06:00:00', '2026-12-10T08:00:00', '2026-12-10T12:30:00', '2026-12-10T17:00:00', '2026-12-11T16:59:00', '2026-12-12T10:00:00',
               '2026-12-13T09:15:30', '2026-12-31T23:00:00']
    for name in ('spec_weekdays', 'glob_weekdays', 'night', 'two_bands', 'touching', 'dated', 'monday_only', 'all_off', 'twenty_four', 'empty'):
        sp, gl = sets[name]
        for horizon, cap in ((3, 40), (60, 1830), (1, 1), (5, 5)):
            for c in cursors[::2]:
                out.append(('snap_to_working', [sp, gl, '2026-12-10', horizon, cap, c], _cal_snap))
            for c in cursors[1::2]:
                for m in (0, 30, 479.5, 480, 1000.25, 33.333333, 0.1 + 0.2, 5000, 3 / 512, 1 + 3 / 512, 1 / 512):
                    out.append(('consume_minutes', [sp, gl, '2026-12-10', horizon, cap, c, m], _cal_consume))
    return out


# ---- さかのぼりの起点（§9.691）-----------------------------------------------------------------------------------------
def _lb_mode(key):
    m = schedule_calc.history_mode(key)
    return [m['key'], m['group'], m['label'], m['hours'], m.get('note')]


def _lb_starts(spec, glob, now):
    try:
        return [_cal_iso(x) for x in schedule_calc._shift_starts(spec, glob, _cal_dt(now))]
    except (ValueError, TypeError):
        return 'Err'


def _lb_from(key, now, spec, glob):
    try:
        at, hours, note = schedule_calc.history_from(key, _cal_dt(now), spec, glob)
    except (ValueError, TypeError, IndexError):
        return 'Err'
    return [_cal_iso(at), hours, note]


def _lb_cases():
    shifts = [[1, '', '1直', '07:00', '15:00', 0, 1, 0], [2, '', '2直', '15:00', '23:00', 1, 1, 0], [3, '', '3直', '23:00', '07:00', 2, 1, -1]]
    sets = {
        'none': ([], []),
        'three': ([], shifts),
        'spec': ([[9, '設備A', '特直', '09:00', '10:00', 0, 1, 0]], shifts),
        'default_off': ([], [[1, '', '夜', '22:00', '06:00', 0, 1, None], [2, '', '昼', '06:00', '22:00', 1, 1, 0]]),
        'two_off': ([], [[1, '', '夜', '22:00', '06:00', 0, 1, 1], [2, '', '昼', '06:00', '22:00', 1, 1, 0]]),
        'dup_start': ([], [[1, '', 'A', '08:00', '16:00', 0, 1, 0], [2, '', 'B', '08:00', '20:00', 1, 1, 0]]),
        'bad_time': ([], [[1, '', 'A', 'xx', '16:00', 0, 1, 0], [2, '', 'B', '07:00', '15:00', 1, 1, 0], [3, '', 'C', '9', '15:00', 2, 1, 0]]),
        'short_row': ([], [[1, '', 'A'], [2, '', 'B', '06:00', '14:00', 1, 1, 0]]),
        'over_24': ([], [[1, '', 'A', '25:30', '08:00', 0, 1, 0]]),
        'bad_minute': ([], [[1, '', 'A', '07:75', '15:00', 0, 1, 0]]),
        'empty_start': ([], [[1, '', 'A', '', '15:00', 0, 1, 0], [2, '', 'B', None, '15:00', 1, 1, 0]]),
        'str_off': ([], [[1, '', '夜', '23:00', '07:00', 0, 1, '-1'], [2, '', '昼', '07:00', '23:00', 1, 1, 0]]),
    }
    keys = ['none', 'h1', 'h2', 'h4', 'h8', 'h12', 'h24', 'd3', 'd7', 'd30', 'today', 'shift', 'all', None, '', 0, 'zzz', 'H8', ' h8', 8, True, [], 'today ']
    nows = ['2026-12-10T00:00:00', '2026-12-10T06:59:59', '2026-12-10T07:00:00', '2026-12-10T10:30:00', '2026-12-10T14:59:59', '2026-12-10T15:00:00',
            '2026-12-10T22:59:59', '2026-12-10T23:00:00', '2026-12-10T23:30:00', '2026-12-11T03:15:00', '2026-12-11T06:00:00', '2026-12-31T23:59:59',
            '2027-01-01T00:00:00', '2028-03-01T05:00:00', '2026-12-10T09:30:00', '2026-12-10T05:00:00']
    out = [('history_mode', [k], _lb_mode) for k in keys]
    for name, (sp, gl) in sets.items():
        for n in nows:
            out.append(('shift_starts', [sp, gl, n], _lb_starts))
            for k in ('today', 'shift', 'all', 'h8', 'd3', 'none', None, 'zzz'):
                out.append(('history_from', [k, n, sp, gl], _lb_from))
    return out


def _act_row(rid, lot='L1', casting='C1', material='M1', **kw):
    """測定データの行（バックアップ表の1行）。`kw` で `payload` の中身と行の列を足す。"""
    basic = {'lotNo': lot, 'castingNo': casting, 'mfgMaterial': material}
    basic.update(kw.pop('basic', {}))
    payload = {'basic': basic}
    for k in ('workTime', 'settings', 'status', 'createdBy', 'createdPc', 'createdAt', 'registeredEquipment'):
        if k in kw:
            payload[k] = kw.pop(k)
    row = {'id': rid, 'updated_at': kw.pop('updated_at', '2026-12-10 10:00:00'), 'payload': json.dumps(payload, ensure_ascii=False)}
    row.update(kw)
    return row


def _act_rows_sets():
    wt = lambda s, e=None: {'startAt': s, 'endAt': e}  # noqa: E731
    sets = {
        'empty': [],
        'one': [_act_row(1, workTime=wt('2026-12-10T08:00:00', '2026-12-10T09:00:00'))],
        'bad_json': [{'id': 1, 'payload': '{'}, {'id': 2, 'payload': ''}, {'id': 3}, _act_row(4)],
        'missing_key': [_act_row(1, lot=''), _act_row(2, casting='  '), _act_row(3, material=None), _act_row(4, lot=0), _act_row(5)],
        'wide_chars': [_act_row(1, lot='ａｂｃ１２３', casting=' c-1 ', material='ｍ１'), _act_row(2, lot='ABC123', casting='C-1', material='M1', updated_at='2026-12-11 00:00:00')],
        'numbers': [_act_row(1, lot=123, casting=1.5, material=True), _act_row(2, lot='123', casting='1.5', material='TRUE')],
        # 同じ鍵の記録が3件（始まりの順と更新の順が食い違う・終わっている／いない）
        'three': [
            _act_row(1, workTime=wt('2026-12-10T08:00:00', '2026-12-10T09:00:00'), updated_at='2026-12-10 09:00:00', status='完了'),
            _act_row(2, workTime=wt('2026-12-10T12:00:00'), updated_at='2026-12-10 12:30:00'),
            _act_row(3, workTime=wt('2026-12-10T10:00:00', '2026-12-10T11:00:00'), updated_at='2026-12-10 11:00:00', status='測定値NG'),
        ],
        'tie_updated': [_act_row(1, updated_at='2026-12-10 10:00:00', workTime=wt('2026-12-10T08:00:00')), _act_row(2, updated_at='2026-12-10 10:00:00', workTime=wt('2026-12-10T08:00:00'))],
        'no_times': [_act_row(1, updated_at='2026-12-10 10:00:00'), _act_row(2, updated_at='2026-12-09 10:00:00', createdAt='2026-12-09 08:00:00'),
                     _act_row(3, updated_at='', createdAt=''), _act_row(4, updated_at=None)],
        'status_only': [_act_row(1, status=' 完了 ', workTime={'startAt': '2026-12-10 08:00:00'}), _act_row(2, status='作業中', workTime={'startAt': '2026-12-10 09:00:00'}, basic={'lotNo': 'L2'}),
                        _act_row(3, status='x', basic={'lotNo': 'L3'}, workTime={'startAt': '2026-12-10 07:00:00', 'endAt': '2026-12-10 07:30:00'})],
        'who': [_act_row(1, createdBy='u1', createdPc='pc1', created_by='u2', created_pc='pc2', created_at='2026-12-01', updated_by=' ub ', updated_pc='up', equipment=' 設備A ',
                         settings={'registeredEquipment': ' 設備B '}, status=' 完了 '),
                _act_row(2, created_by='u2', created_pc='pc2', created_at=' 2026-12-01 ', equipment='設備A', registeredEquipment='設備C'),
                _act_row(3, settings={}, registeredEquipment='', equipment=None, status=None)],
        'mixed_keys': [_act_row(i, lot='L%d' % (i % 3), casting='C', material='M', updated_at='2026-12-10 %02d:00:00' % (i + 1),
                                workTime=wt('2026-12-10T%02d:00:00' % (i + 1), '2026-12-10T%02d:30:00' % (i + 1) if i % 2 else None)) for i in range(7)],
        'basic_odd': [_act_row(1, basic={'lotNo': None}), {'id': 2, 'payload': json.dumps({'basic': None})}, {'id': 3, 'payload': json.dumps({})},
                      {'id': 4, 'payload': json.dumps({'basic': {'lotNo': 'a', 'castingNo': 'b', 'mfgMaterial': 'c'}, 'workTime': None, 'settings': None})}],
    }
    return sets


def _act_index(rows):
    return schedule_calc._build_actual_index(rows)


def _act_assign(rows, plans):
    out = schedule_calc.assign_actuals(_act_index(rows), [(pid, tuple(k), c) for pid, k, c in plans])
    return sorted([[pid, a['id']] for pid, a in out.items()])


def _act_match(rows, lot, casting, material):
    a = schedule_calc.match_actual(_act_index(rows), lot, casting, material)
    return None if a is None else a['id']


def _act_cases():
    out = []
    sets = _act_rows_sets()
    for name, rows in sets.items():
        out.append(('build_actual_index', [rows], lambda r: list(_act_index(r).values())))
    for v in _TEXTS + ['  ｆｏｏ ', 'ｌｏｔ-１', 0, '0', False]:
        out.append(('normalize_match_key', [v], schedule_calc.normalize_match_key))
    acts = [{}, {'endAt': '2026-12-10T09:00:00'}, {'status': '完了'}, {'status': ' 測定値NG '}, {'status': '作業中'}, {'status': None},
            {'startAt': '2026-12-10 08:00:00', 'createdAt': 'x', 'updatedAt': 'y'}, {'createdAt': '2026-12-10 07:00:00', 'updatedAt': 'y'},
            {'updatedAt': '2026-12-10 06:00:00.123456'}, {'startAt': None, 'createdAt': '', 'updatedAt': ''},
            {'endAt': '2026-12-10 09:00:00', 'updatedAt': '2026-12-11 09:00:00'}, {'status': '完了', 'updatedAt': '2026-12-11 09:00:00'},
            {'status': '完了', 'endAt': None, 'updatedAt': None}, {'startAt': 5, 'endAt': 6}]
    for a in acts:
        out.append(('record_finished', [a], schedule_calc.record_finished))
        out.append(('record_at', [a], schedule_calc._record_at))
        out.append(('record_end', [a], schedule_calc._record_end))
    keys = [['L1', 'C1', 'M1'], ['L2', 'C', 'M'], ['L0', 'C', 'M'], ['L1', 'C', 'M'], ['ABC123', 'C-1', 'M1'], ['NOPE', 'X', 'Y']]
    creates = ['2026-12-10T07:00:00', '2026-12-10 07:30:00', '2026-12-10T09:30:00', '2026-12-10T10:30:00', '2026-12-10T11:30:00', '2026-12-10T13:00:00', '', None, '2026-12-09T00:00:00',
               '2026-12-10T08:00:00', '2026-12-10T10:00:00', '2026-12-10 12:00:00', '2026-12-10T09:00:00', '2026-12-10T11:00:00']
    for name, rows in sets.items():
        k = ['L1', 'C1', 'M1'] if name not in ('wide_chars', 'mixed_keys') else (['ABC123', 'C-1', 'M1'] if name == 'wide_chars' else ['L1', 'C', 'M'])
        for combo in ([0], [0, 1], [0, 2, 4], [2, 3, 5], [1, 2, 3, 4], [6, 7], [8, 0], [5, 4, 3, 2, 1, 0], [9], [9, 10, 11], [10, 12], [13, 11], [9, 12, 13, 0]):
            plans = [[10 + i, k, creates[c]] for i, c in enumerate(combo)]
            out.append(('assign_actuals', [rows, plans], _act_assign))
        out.append(('assign_actuals', [rows, [[1, k, creates[0]], [2, keys[5], creates[0]], [3, keys[1], creates[1]], [4, keys[2], creates[2]]]], _act_assign))
        out.append(('assign_actuals', [rows, [[2, k, '2026-12-10T10:30:00'], [1, k, '2026-12-10T10:30:00']]], _act_assign))
        for lot, cas, mat in (('L1', 'C1', 'M1'), (' l1 ', 'c1', 'ｍ1'), ('ａｂｃ１２３', 'C-1', 'M1'), ('L1', '', 'M1'), (None, 'C', 'M'), ('L1', 'C1', None), ('L1', 'C', 'M'), (123, 1.5, True)):
            out.append(('match_actual', [rows, lot, cas, mat], _act_match))
    return out


_ST_DTS = ['', None, '2026-12-10', '2026-12-10T08:30', '2026-12-10 08:30', '2026-12-10T08:30:45', '2026-12-10T08:30:45.123', '2026-12-10T08:30:45.123456',
           '2026-12-10T08:30:45.1234567', '2026-12-10T08', '2026-12-10T08:30:45.5', '2026-02-30', '2026-13-01', '2026-12-10T24:00', '2026-12-10T08:60',
           '2026-12-10T08:30:61', '2026/12/10', 'abc', '2026-12-10T', '2026-12-10T8:30', '2026-12-10T08:3', '2026-12-10T08:30:4', '0001-01-01', '0000-01-01',
           '2028-02-29T23:59:59', '2026-12-10x08:30', ' 2026-12-10', '2026-1-1', '2026-12-10T08:30:45.', '2026-12-10T08-30']


def _st_parse(v):
    try:
        dt = schedule_calc._parse_dt(v)
    except (ValueError, TypeError):
        return 'err'
    return None if dt is None else dt.isoformat(timespec='microseconds')


def _st_manual(start, end, est, uid, pc, now):
    try:
        r = schedule_calc.manual_payload(start, end, est, uid, pc, datetime.datetime.fromisoformat(now))
    except ValueError as e:
        return 'Err: ' + str(e)
    r.pop('at')
    return r


def _st_cases():
    out = [('parse_dt', [v], _st_parse) for v in _ST_DTS]
    for stored in (None, '', '予定', '完了', '取消', '着手', '作業中', 0, '  完了 '):
        for actual in (None, {}, {'startAt': '2026-12-10T08:00:00'}, {'endAt': '2026-12-10T09:00:00'}, {'status': '完了'}, {'status': '測定値NG', 'startAt': 'x'},
                       {'status': '作業中', 'startAt': None}, {'startAt': '', 'status': ''}):
            out.append(('derive_state', [stored, actual], schedule_calc.derive_state))
    saved = [None, '', '{}', '[]', '5', '{', 'null', '"x"', '{"a": 1}', '{"values": {"a": 1}}', '{"values": {}, "joinName": "J"}', '{"values": [1], "a": 2}',
             '{"values": {"a": 1}, "finishedAt": "2026-12-10T09:00", "startedAt": "2026-12-10T08:00", "joinName": "突合", "finishWhen": "hit"}',
             '{"a": 1, "finishedAt": 5, "startedAt": "", "joinName": null, "finishWhen": 0}', '{"values": "x", "finishedAt": " "}', 0, [], {'a': 1}]
    out += [('saved_actual_source', [v], schedule_calc.saved_actual_source) for v in saved]
    entries = [{}, {'startedAt': '2026-12-10T08:00:30', 'finishedAt': '2026-12-10T09:30:59'}, {'startedAt': '2026-12-10T09:00', 'finishedAt': '2026-12-10T08:00'},
               {'startedAt': '2026-12-10T08:00', 'finishedAt': '2026-12-10T08:00', 'finishedBy': ' 突合A '}, {'startedAt': 'x', 'finishedAt': '2026-12-10T08:00'},
               {'startedAt': '2026-12-10T08:00', 'finishedAt': ''}, {'startedAt': 5, 'finishedAt': 6}, {'startedAt': '2026-12-10', 'finishedAt': '2026-12-11 01:02:03.9', 'finishedBy': 'B'},
               {'startedAt': None, 'finishedAt': None, 'finishedBy': 'z'}, {'startedAt': '2026-12-10T08:00', 'finishedAt': '2026-12-10T08:00:59'}]
    out += [('join_times', [e], schedule_calc.join_times) for e in entries]
    raws = [None, '', '{}', '[]', '{', '{"startAt": "2026-12-10T08:00"}', '{"endAt": "2026-12-10T09:00"}', '{"startAt": "a", "endAt": "b"}', 'null', '5',
            '{"startAt": "2026-12-10T08:00", "endAt": "2026-12-10T09:00", "minutes": 60}', '{"startAt": "", "endAt": "x"}', 0, {'a': 1}]
    out += [('manual_times', [r], schedule_calc.manual_times) for r in raws]
    now = '2026-12-10T12:00:00'
    starts = ['2026-12-10T08:00', '2026-12-10T08:00:59', ' 2026-12-10 08:30 ', '2026-12-10T12:01', '2026-12-10T12:01:59', '2026-12-10T12:02', '', None, 'x', 0, '2026-12-10', '2026-12-09T23:59']
    ends = [None, '', '2026-12-10T09:00', '2026-12-10T07:00', '2026-12-10T08:00', '2026-12-10T08:00:30', 'zz', 0, ' 2026-12-10T10:15:59 ', '2026-12-11T00:00']
    ests = [None, 30, 30.5, 0, 0.1 + 0.2, 479.5, 1000.25, 33.333333, 3 / 512, 1 + 3 / 512, 1 / 512, -1, -30.5, -3 / 512, 1e6, 5, 60]
    for st in starts:
        for en in ends:
            for est in (None, 30, 30.5, -1):
                out.append(('manual_payload', [st, en, est, 'u1', 'pc1', now], _st_manual))
    for est in ests:
        for st in ('2026-12-10T08:00', '2026-12-10T08:00:59', '2026-12-10T11:59'):
            out.append(('manual_payload', [st, None, est, 'u', 'p', now], _st_manual))
            out.append(('manual_payload', [st, '', est, None, None, now], _st_manual))
    return out


def _un_rows():
    """計画外の合成の材料（設備・時刻・状態のばらつき）。"""
    def r(i, lot, eq, st=None, en=None, status='', upd='2026-12-10 10:00:00', **kw):
        wt = {'startAt': st, 'endAt': en}
        return _act_row(i, lot=lot, casting='C', material='M', workTime=wt, status=status, updated_at=upd, equipment=eq,
                        basic=dict({'inspectionNo': 'I%d' % i, 'purposeName': ' 用途 ', 'customer': '', 'delivery': None, 'orderNo': 0, 'mfgTemper': 'T'}, **kw))
    return [
        r(1, 'A1', '設備A', '2026-12-10T08:00:00'),                                        # 作業中
        r(2, 'A2', ' 設備Ａ ', '2026-12-10T06:00:00', '2026-12-10T07:00:00', '完了'),      # 1時間前に終わった
        r(3, 'A3', '設備a', '2026-12-09T20:00:00', '2026-12-09T21:00:00', '完了'),         # 15時間前
        r(4, 'A4', '設備A', '2026-12-10T05:00:00', None, '完了'),                            # 終了なし・状態が完了
        r(5, 'B1', '設備B', '2026-12-10T08:00:00'),                                        # 別の設備
        r(6, 'A5', '設備A', None),                                                          # 開始なし
        r(7, 'A6', '設備A', '2026-12-10T09:30:00'),                                        # 作業中（遅い開始）
        r(8, 'A7', '設備A', '2026-12-10 04:00:00', '2026-12-10 04:00:00', ''),             # 終了＝開始（完了）
        r(9, 'A8', '', '2026-12-10T07:00:00'),                                              # 設備なし
        r(10, 'A9', '設備A', '2026-12-10T11:00:00', '2026-12-10T11:30:00', '測定値NG', upd='2026-12-10 11:30:00'),
        r(11, 'A10', '設備A', '2026-12-10T04:00:00', '2026-12-10T04:00:00', '完了'),       # ちょうど8時間前
        r(12, 'A11', '設備A', '2026-12-10T08:00:00', '2026-12-10T04:00:00', '完了'),       # 終わりが始まりより前
    ]


def _un_call(rows, equipment, matched, now, hours):
    idx = _act_index(rows)
    try:
        running, done = schedule_calc.unplanned_entries(idx, equipment, {tuple(k) for k in matched}, datetime.datetime.fromisoformat(now), hours)
    except ValueError as e:
        return 'Err: ' + str(e)
    return [running, done]


def _adv_call(rows, entry, detail):
    idx = _act_index(rows)
    return schedule_calc.advance_note(entry, detail, schedule_calc._lot_index(idx))


def _un_cases():
    out = []
    rows = _un_rows()
    now = '2026-12-10T12:00:00'
    for eq in ('設備A', ' 設備ａ ', '設備B', '', None, '設備C'):
        for hours in (None, 0, 1, 2, 8, 24, 0.5, 1 / 3, 1 / 3600, 1.5 / 512, 3 / 4096, '8', 'abc', True, False, -1, -0.5, 1e6, 100.25, 0.1 + 0.2):
            out.append(('unplanned_entries', [rows, eq, [], now, hours], _un_call))
    keys = [['A1', 'C', 'M'], ['A2', 'C', 'M'], ['B1', 'C', 'M'], ['X', 'C', 'M']]
    for matched in ([], [keys[0]], [keys[0], keys[1]], keys[:3], [keys[3]]):
        for hours in (None, 24):
            out.append(('unplanned_entries', [rows, '設備A', matched, now, hours], _un_call))
    for n in ('2026-12-10T12:00:00', '2026-12-10T08:00:00', '2026-12-10T04:00:00', '2026-12-09T00:00:00', '2026-12-10T12:00:00.5'):
        out.append(('unplanned_entries', [rows, '設備A', [], n, 8], _un_call))
    out.append(('unplanned_entries', [[], '設備A', [], now, 8], _un_call))
    out.append(('unplanned_entries', [rows + [_act_row(99, lot='Z', casting='C', material='M', workTime={'startAt': 'zzz'}, equipment='設備A')], '設備A', [], now, 8], _un_call))
    out.append(('unplanned_entries', [rows + [_act_row(98, lot='Y', casting='C', material='M', workTime={'startAt': '2026-12-10T01:00:00', 'endAt': 'zzz'}, status='完了', equipment='設備A')], '設備A', [], now, 8], _un_call))
    out += [('unplanned_detail', [b], schedule_calc._unplanned_detail) for b in
            ({}, {'lotNo': 'a', 'castingNo': ' ', 'inspectionNo': 0, 'mfgMaterial': None, 'orderNo': False, 'customer': '会社', 'equipment': ' X '}, {'delivery': 1.5, 'purposeName': ''})]
    # 完了にならない理由
    sets = _act_rows_sets()
    sets['advance'] = [
        _act_row(1, lot='L1', casting='C1', material='M1', workTime={'startAt': '2026-12-10T08:00:00', 'endAt': '2026-12-10T09:00:00'}, status='完了'),
        _act_row(2, lot='L2', casting='C9', material='M1', workTime={'startAt': '2026-12-10T08:00:00', 'endAt': '2026-12-10T09:00:00'}, status='完了'),
        _act_row(3, lot='L3', casting='C1', material='M9', workTime={'startAt': '2026-12-10T08:00:00'}, status='完了', updated_at='2026-12-10 11:00:00'),
        _act_row(4, lot='L3', casting='C1', material='M1', workTime={'startAt': '2026-12-10T08:00:00'}, status='作業中', updated_at='2026-12-10 12:00:00'),
        _act_row(5, lot='L4', casting='C1', material='M1', workTime={'startAt': '2026-12-10T08:00:00'}, status='作業中'),
        # 同じロットで鋳造番号が違う完了が2件（更新時刻が同じ＝先のほうを選ぶ・違うなら新しいほう）
        _act_row(7, lot='L6', casting='C1', material='M1', workTime={'startAt': '2026-12-10T08:00:00', 'endAt': '2026-12-10T09:00:00'}, status='完了', updated_at='2026-12-10 11:00:00'),
        _act_row(8, lot='L6', casting='C2', material='M1', workTime={'startAt': '2026-12-10T08:00:00', 'endAt': '2026-12-10T09:00:00'}, status='完了', updated_at='2026-12-10 11:00:00'),
        _act_row(9, lot='L7', casting='C1', material='M1', workTime={'startAt': '2026-12-10T08:00:00', 'endAt': '2026-12-10T09:00:00'}, status='完了', updated_at='2026-12-10 10:00:00'),
        _act_row(10, lot='L7', casting='C2', material='M1', workTime={'startAt': '2026-12-10T08:00:00', 'endAt': '2026-12-10T09:00:00'}, status='完了', updated_at='2026-12-10 12:00:00'),
        _act_row(6, lot='L5', casting='', material='', workTime={'startAt': '2026-12-10T08:00:00', 'endAt': '2026-12-10T09:00:00'}),
    ]
    entries = [
        {'kind': '作業', 'state': '予定', 'lotNo': 'L1', 'castingNo': 'C1'}, {'kind': '作業', 'state': '予定', 'lotNo': 'ｌ１', 'castingNo': 'ｃ１'},
        {'kind': '作業', 'state': '予定', 'lotNo': 'L2', 'castingNo': 'C1'}, {'kind': '作業', 'state': '予定', 'lotNo': 'L3', 'castingNo': 'C1'},
        {'kind': '作業', 'state': '予定', 'lotNo': 'L4', 'castingNo': 'C1'}, {'kind': '作業', 'state': '予定', 'lotNo': 'L5', 'castingNo': 'C1'}, {'kind': '作業', 'state': '予定', 'lotNo': 'L6', 'castingNo': 'C1'},
        {'kind': '作業', 'state': '予定', 'lotNo': 'L6', 'castingNo': 'C2'}, {'kind': '作業', 'state': '予定', 'lotNo': 'L7', 'castingNo': 'C1'}, {'kind': '作業', 'state': '予定', 'lotNo': 'L7', 'castingNo': 'C2'},
        {'kind': '作業', 'state': '予定', 'lotNo': 'L5', 'castingNo': ''}, {'kind': '作業', 'state': '予定', 'lotNo': '', 'castingNo': 'C1'},
        {'kind': '設備停止', 'state': '予定', 'lotNo': 'L1'}, {'kind': '作業', 'state': '完了', 'lotNo': 'L1'}, {'kind': '作業', 'state': '予定', 'lotNo': 'L1', 'parentId': 5},
        {'kind': '作業', 'state': '予定', 'lotNo': 'L1', 'parentId': 0}, {'kind': '作業', 'state': '予定', 'lotNo': 'L1', 'unplanned': True},
        {'kind': '作業', 'state': '予定', 'lotNo': 'Q', 'missingReason': '突合キーが読めません', 'missingFromWork': None},
        {'kind': '作業', 'state': '予定', 'lotNo': 'Q', 'missingReason': '完了突合の設定がありません', 'missingFromWork': None},
        {'kind': '作業', 'state': '予定', 'lotNo': 'Q', 'missingReason': '', 'missingFromWork': None}, {'kind': '作業', 'state': '予定', 'lotNo': 'Q', 'missingReason': 'x', 'missingFromWork': False},
        {'kind': '作業', 'state': '予定', 'lotNo': 'Q', 'missingReason': 'x'},
    ]
    details = [{}, {'lotNo': 'L1', 'castingNo': 'C1', 'mfgMaterial': 'M1'}, {'lotNo': 'L1', 'castingNo': 'C2', 'mfgMaterial': 'M1'}, {'lotNo': 'L1', 'mfgMaterial': 'M1'},
               {'lotNo': 'L2', 'castingNo': 'C1', 'mfgMaterial': ' ｍ１ '}, {'lotNo': 'L3', 'castingNo': 'c1', 'mfgMaterial': 'M1'}, {'mfgMaterial': 'M1'}]
    for name in ('advance', 'one', 'wide_chars', 'empty'):
        for e in entries:
            for d in details:
                out.append(('advance_note', [sets[name], e, d], _adv_call))
    return out


def _el_cases():
    mr = master_repo
    out = [('normalize_master_edit', [v], mr.normalize_master_edit) for v in _EL_VALUES]
    out += [('master_edit_rank', [v], mr.master_edit_rank) for v in _EL_VALUES]
    out += [('master_edit_cap', [r], mr.master_edit_cap) for r in _RL_ROLES]
    out += [('master_edit_options', [r], mr.master_edit_options) for r in _RL_ROLES]
    out += [('master_edit_effective', [r, v], mr.master_edit_effective) for r in _RL_ROLES for v in _EL_VALUES]
    out += [('master_edit_can', [v, a, sc], mr.master_edit_can) for v in _EL_VALUES for a in ('open', 'write', 'x') for sc in ('field', 'admin', '', None)]
    out += [('master_edit_capabilities', [r, v], mr.master_edit_capabilities) for r in _RL_ROLES for v in _EL_VALUES]
    out += [('master_scope_of', [k], mr.master_scope_of) for k in _EL_KEYS]
    out += [('master_edit_check', [r, v], mr.master_edit_check) for r in _RL_ROLES for v in _EL_VALUES]
    out += [('normalize_column_edit', [v], mr.normalize_column_edit) for v in _EL_VALUES]
    out += [('column_edit_can', [v, a], mr.column_edit_can) for v in _EL_VALUES for a in ('own', 'common', 'x')]
    out += [('column_edit_capabilities', [v], mr.column_edit_capabilities) for v in _EL_VALUES]
    out += [('column_edit_applies', [t], mr.column_edit_applies) for t in _EL_TARGETS]
    out += [('column_edit_for_target', [v, t], mr.column_edit_for_target) for v in _EL_VALUES for t in _EL_TARGETS]
    out += [('column_edit_check', [v, o, t], mr.column_edit_check) for v in _EL_VALUES for o in ('', 'u', None) for t in _EL_TARGETS]
    out += _el_write_cases()
    return out + _el_rows_cases()


def _el_write_cases():
    """書込ガードの「マスタ編集の段」。Python の表の全部の項目を当てる（写し間違いを見つける）。"""
    mr = master_repo
    eps = (list(mr.MASTER_EDIT_EXEMPT_ENDPOINTS) + list(mr.MASTER_EDIT_INLINE_ENDPOINTS) + list(mr._ADMIN_WRITE_ENDPOINTS)
           + ['masters.equipment_master_register', 'masters.stop_reason_register', 'path_config.x', '', None, 'schedule.plan_add'])
    bps = list(mr.MASTER_WRITE_BLUEPRINTS) + ['schedule', 'measurement', 'tables', 'presence', '', None]
    out = [('master_write_scope', [b, e], mr.master_write_scope) for b in bps for e in eps]
    roles = [None, '開発者', 'メンテナンス者', '一般ユーザー', '設備作業者']
    levels = ['編集可', '部分的編集可', '閲覧のみ', '非表示', '']
    # 網の対象の Blueprint は全部の項目を・対象外は数本だけ（対象外は項目に関わらず通る）
    out += [('master_write_check', [r, v, b, e], mr.master_write_check) for r in roles for v in levels
            for b in mr.MASTER_WRITE_BLUEPRINTS for e in eps]
    out += [('master_write_check', [r, v, b, e], mr.master_write_check) for r in roles[:3] for v in levels[:3]
            for b in ('schedule', 'measurement', '', None) for e in eps[:3]]
    return out


def _sc_validate(pairs):
    import os
    import unittest.mock as mock
    with mock.patch.dict(os.environ, _PENV):
        try:
            return ['ok', storage_layout.validate_local_config(dict(pairs))]
        except storage_layout.LocalConfigError as e:
            return ['err', str(e)]


_SC_PATHS = ['/data/db', ' /data/db/ ', '/', '//', 'C:\\', 'C:\\x\\', 'D:/y/', '\\\\srv\\share\\', '//srv/s', 'rel', './x', '..', '  ', '', None, 0,
             '%WLP_A%/x', '%WLP_A%', '%WLP_NOPE%/x', '$WLP_NOPE', '${WLP_NOPE}/y', '~/x', 'C:', 'C:x', '1:\\x', 'x:\\', '/a/b/../c', '/a//b',
             'D:\\Box\\x', 'Google Drive/y', '日本語/db', '/a\\']
_SC_ROWS = [
    [{'key': 'master', 'path': '/s/m.db'}, {'key': 'schedule', 'path': '/s/p.db'}, {'key': 'recordsShare', 'path': '/s'}, {'key': 'x', 'path': ''}],
    [{'key': 'master', 'path': '/s/m.db'}, {'key': 'schedule', 'path': '/t/p.db'}, {'key': 'recordsShare', 'path': '/s'}],
    [{'key': 'master', 'path': '/s/m.db'}, {'key': 'schedule', 'path': ''}, {'key': 'recordsShare', 'path': '/s'}],
    [{'key': 'master', 'path': '/s//m.db'}, {'key': 'schedule', 'path': '/s/./p.db'}, {'key': 'recordsShare', 'path': '/s/'}],
    [{'key': 'master', 'path': '/s/m.db'}, {'key': 'schedule', 'path': '/s/p.db'}],
    [{'key': 'master', 'path': 'm.db'}, {'key': 'schedule', 'path': 'p.db'}, {'key': 'recordsShare', 'path': '.'}],
    [], [{'key': 'a', 'path': 'x'}],
]


def _sc_cases():
    out = [('kind_of', [v], storage_layout.kind_of) for v in _SC_PATHS]
    out += [('is_absolute', [v], storage_layout._is_absolute) for v in _SC_PATHS]
    for k in ('db_dir', 'master_db_path', 'records_db_path'):
        out += [('validate_local_config', [[[k, v]]], _sc_validate) for v in _SC_PATHS]
    out += [('validate_local_config', [[['master_share_mode', v]]], _sc_validate) for v in (None, '', 'auto', 'on', 'off', ' on ', 'ON', 'x', 1)]
    out += [('validate_local_config', [pairs], _sc_validate) for pairs in (
        [], [['zz', 'x']], [['db_dir', 'rel'], ['zz', 'x']], [['db_dir', '/a'], ['master_db_path', 'b'], ['records_db_path', '/c/'], ['master_share_mode', 'x']],
        [['master_share_mode', 'on'], ['db_dir', '%WLP_A%/x']], [['a', 1], ['b', 2]])]
    out += [('same_root', [rows], storage_layout.same_root) for rows in _SC_ROWS]
    return out


_SE_NOW = '2026-12-10T12:00:00'
_SE_TIMES = ['2026-12-10T06:00', '2026-12-10T07:30', '2026-12-10T08:00', '2026-12-10T09:15', '2026-12-10T10:00', '2026-12-10T11:00', '2026-12-10T11:45',
             '2026-12-10T12:00', '2026-12-10T12:30', '2026-12-10T14:00', '2026-12-10T08:00:30', 'zz']
_SE_MINS = [0, 10, 30, 45.5, 60, 0.25, 120, 90, 15]


def _se_scenarios(n, seed):
    """予定の並びのばらつき（種付きの乱数・表は固定）。時刻は「いま」の前後・食い違い・読めない字を混ぜる。"""
    import random
    rnd = random.Random(seed)
    out = []
    pick = rnd.choice
    for _ in range(n):
        entries, mins = [], {}
        for i in range(1, rnd.randint(1, 6) + 1):
            kind = '作業' if rnd.random() < 0.55 else '設備停止'
            e = {'id': i, 'kind': kind, 'state': pick(['予定', '予定', '着手', '完了', '取消']), 'lotNo': pick(['L%d' % i, '', None]), 'title': 'T%d' % i}
            r = rnd.random()
            if r < 0.3:
                e['actual'] = {'startAt': pick(_SE_TIMES), 'endAt': pick([None, ''] + _SE_TIMES), 'id': pick(['', 'r%d' % i, None]), 'startFrom': pick(['', '開始判定'])}
            elif r < 0.35:
                e['actual'] = {}
            if rnd.random() < 0.2:
                e['manual'] = {'startAt': pick(_SE_TIMES), 'endAt': pick([None] + _SE_TIMES)}
            if rnd.random() < 0.15:
                e['fixedStart'] = pick(_SE_TIMES)
            if rnd.random() < 0.15:
                e['finishedAt'] = pick(_SE_TIMES)
            if rnd.random() < 0.2:
                e['autoDone'] = True
            if rnd.random() < 0.07:
                e['unplanned'] = True
            if rnd.random() < 0.06:
                e['parentId'] = 1
            if rnd.random() < 0.1:
                e['passedAt'] = pick(_SE_TIMES)
            entries.append(e)
            mins[str(i)] = pick(_SE_MINS)
        out.append((entries, mins))
    return out


def _se_run(fn, entries, now, mins, *extra):
    """Python の側を呼ぶ。保存の時刻（`at`）は現在時刻なので外す。例外は 'Err'。"""
    import copy
    es = copy.deepcopy(entries)
    mo = lambda e: float(mins.get(str(e['id']), 0.0))  # noqa: E731
    try:
        fn(es, datetime.datetime.fromisoformat(now), mo, *extra) if fn.__name__ in ('_settle_passed_stops', '_settle_started_stops', '_settle_rows') else fn(es, mo)
    except (ValueError, TypeError):
        return 'Err'
    for e in es:
        for k in ('manual', 'stopTimesToSave'):
            if isinstance(e.get(k), dict):
                e[k].pop('at', None)
    return es


def _se_call(fun, entries, now, mins):
    return _se_run(getattr(schedule_calc, '_' + fun), entries, now, mins)


def _se_started_call(entries, now, mins, derive):
    return _se_run(schedule_calc._settle_started_stops, entries, now, mins, derive)


def _se_between_call(entries, target):
    planned = [e for e in entries if not e.get('unplanned') and e.get('parentId') is None]
    prev, stops, pe = schedule_calc._strict_between(planned, entries[target])
    return [prev['id'] if prev else None, [e['id'] for e in stops], pe.isoformat(timespec='minutes') if pe else None]


def _se_alloc_call(entries, idxs, prev_end, start, mins):
    mo = lambda e: float(mins.get(str(e['id']), 0.0))  # noqa: E731
    pe = datetime.datetime.fromisoformat(prev_end) if prev_end else None
    return list(schedule_calc._strict_allocate([entries[i] for i in idxs], pe, datetime.datetime.fromisoformat(start), mo))


def _se_cases():
    out = []
    for k, (es, mins) in enumerate(_se_scenarios(700, 20261210)):
        for fun in ('settle_rows', 'settle_passed_stops', 'settle_stop_times', 'times_prompts'):
            if fun == 'settle_rows' or k % 2 == 0:
                out.append((fun, [es, _SE_NOW, mins], lambda e, n, m, f=fun: _se_call(f, e, n, m)))
        if k % 2 == 1:
            for derive in (True, False):
                out.append(('settle_started_stops', [es, _SE_NOW, mins, derive], _se_started_call))
        planned = [i for i, e in enumerate(es) if not e.get('unplanned') and e.get('parentId') is None]
        for t in planned[:2]:
            out.append(('strict_between', [es, t], _se_between_call))
    # 分け方（見積の比・端数・前の終わりが食い違う・見積0）
    es = [{'id': i, 'kind': '設備停止', 'state': '予定', 'title': 'S%d' % i} for i in range(1, 5)]
    for mins in ({}, {'1': 10, '2': 20, '3': 30, '4': 40}, {'1': 0.5, '2': 0.25, '3': 7}, {'1': 1, '2': 1, '3': 1}, {'1': -5, '2': 10}):
        for n in (1, 2, 3, 4):
            for pe in (None, '2026-12-10T08:00', '2026-12-10T09:30', '2026-12-10T10:00', '2026-12-10T10:01'):
                for st in ('2026-12-10T10:00', '2026-12-10T10:00:30', '2026-12-10T08:59'):
                    out.append(('strict_allocate', [es, list(range(n)), pe, st, mins], _se_alloc_call))
    # 境目（ちょうど等しい）: 固定した開始＋見積＝いま／前の終わり＝開始（手で入れた終わりだけ・索引に無い）
    st = lambda i, **kw: dict({'id': i, 'kind': '設備停止', 'state': '予定', 'title': 'S%d' % i, 'lotNo': ''}, **kw)  # noqa: E731
    wk = lambda i, **kw: dict({'id': i, 'kind': '作業', 'state': '予定', 'title': 'W%d' % i, 'lotNo': 'L%d' % i}, **kw)  # noqa: E731
    out.append(('settle_passed_stops', [[st(1, fixedStart='2026-12-10T11:30')], _SE_NOW, {'1': 30}], lambda e, n, m: _se_call('settle_passed_stops', e, n, m)))
    out.append(('settle_passed_stops', [[st(1, fixedStart='2026-12-10T11:30:30')], _SE_NOW, {'1': 30}], lambda e, n, m: _se_call('settle_passed_stops', e, n, m)))
    for pe in ('2026-12-10T10:00', '2026-12-10T09:59', '2026-12-10T10:01'):
        es = [wk(1, state='完了', manual={'endAt': pe}), st(2), st(3), wk(4, state='完了', actual={'startAt': '2026-12-10T10:00', 'endAt': '2026-12-10T11:00'})]
        for mins in ({'2': 30, '3': 30}, {'2': 10, '3': 50}, {}):
            out.append(('settle_stop_times', [es, _SE_NOW, mins], lambda e, n, m: _se_call('settle_stop_times', e, n, m)))
    # 手で時刻を入れた停止の終わりが前のロットの終わりと同じ時刻（動かさない側）
    for t in ('2026-12-10T08:00', '2026-12-10T09:00', '2026-12-10T09:30'):
        es = [wk(1, state='完了', manual={'endAt': '2026-12-10T09:00'}), st(2, manual={'startAt': '2026-12-10T08:00', 'endAt': t}), st(3),
              wk(4, state='完了', actual={'startAt': '2026-12-10T10:00', 'endAt': '2026-12-10T11:00'})]
        out.append(('settle_stop_times', [es, _SE_NOW, {'3': 20}], lambda e, n, m: _se_call('settle_stop_times', e, n, m)))
        out.append(('strict_between', [es, 3], _se_between_call))
    # 見積が0の停止が連なる（開始と同じ時刻に重なる側）
    es = [st(i) for i in (1, 2, 3)]
    for pe in ('2026-12-10T09:00', '2026-12-10T10:00'):
        out.append(('strict_allocate', [es, [0, 1, 2], pe, '2026-12-10T10:00', {}], _se_alloc_call))
        out.append(('strict_allocate', [es, [0, 1, 2], pe, '2026-12-10T10:00', {'1': 0, '2': 5, '3': 0}], _se_alloc_call))
    return out


def _sx_scenarios(n, seed):
    """開始・終了の計画の材料（`_se_scenarios` に開始判定・実績の身元を足す）。"""
    import random
    rnd = random.Random(seed)
    out = []
    for es, mins in _se_scenarios(n, seed):
        for e in es:
            if rnd.random() < 0.15:
                e['startFlag'] = rnd.choice([None, {'at': '2026-12-10T08:00'}])
            if rnd.random() < 0.15:
                e.setdefault('actual', {})
                if isinstance(e['actual'], dict):
                    e['actual']['startFrom'] = rnd.choice(['開始判定', '', '前の終わり'])
        out.append((es, mins))
    return out


def _sx_wrap(fn):
    def call(entries, now, mins, *rest):
        import copy
        es = copy.deepcopy(entries)
        mo = lambda e: float(mins.get(str(e['id']), 0.0))  # noqa: E731
        try:
            r = fn(es, datetime.datetime.fromisoformat(now), mo, *rest)
        except (ValueError, TypeError):
            return 'Err'
        if isinstance(r, dict) and isinstance(r.get('manual'), dict):
            r['manual'].pop('at', None)
        return r
    return call


_sx_top = lambda entries, now, mins: schedule_calc.strict_top(entries)  # noqa: E731
_sx_plan = _sx_wrap(lambda es, now, mo, tid: schedule_calc.strict_start_plan(es, tid, now, mo))
_sx_prog = _sx_wrap(lambda es, now, mo, tid, act: schedule_calc.progress_plan(es, tid, act, now, mo))


def _sx_caps(entries, now, mins):
    return [schedule_calc.progress_caps(e) for e in entries]


def _sx_apply(entry, actual, raw):
    import copy
    e = copy.deepcopy(entry)
    schedule_calc._apply_start_flag(e, copy.deepcopy(actual), raw)
    return e


def _sx_merge(current, sid, pid, on):
    try:
        return schedule_calc.stop_skips_merge(current, sid, pid, on)
    except ValueError:
        return 'Err'


def _sx_chains():
    """意図して組んだ並び（前のロット・あいだの停止・一番上のロット）。乱数だけでは開始・終了の道に入る並びが少ない。"""
    out = []
    mins = {'1': 30, '2': 20, '3': 40, '4': 10, '5': 60, '6': 15}
    done = {'id': 1, 'kind': '作業', 'state': '完了', 'lotNo': 'L1', 'actual': {'startAt': '2026-12-10T07:00', 'endAt': '2026-12-10T09:00', 'id': 'r1'}}
    for prev in (None, done, dict(done, actual={'startAt': '2026-12-10T07:00', 'endAt': '2026-12-10T13:00', 'id': 'r1'}), dict(done, state='着手'), dict(done, manual={'startAt': '2026-12-10T07:00'}, actual=None)):
        for nstop in (0, 1, 2):
            for top_state in ('予定', '着手', '完了'):
                for busy in (False, True):
                    es = [] if prev is None else [dict(prev)]
                    for i in range(nstop):
                        es.append({'id': 2 + i, 'kind': '設備停止', 'state': '予定', 'title': 'S%d' % i, 'lotNo': ''})
                    es.append({'id': 4, 'kind': '作業', 'state': top_state, 'lotNo': 'L4'})
                    if busy:
                        es.append({'id': 5, 'kind': '作業', 'state': '着手', 'lotNo': 'L5', 'unplanned': True})
                    out.append((es, mins))
    for kind in ('作業', '設備停止'):
        for state in ('予定', '着手'):
            for actual in (None, {'startAt': '2026-12-10T10:00', 'startFrom': '開始判定'}, {'startAt': '2026-12-10T10:00', 'startFrom': '開始判定', 'id': 'r'}, {'startAt': '2026-12-10T13:00', 'startFrom': '開始判定'},
                           {'startAt': 'zz', 'startFrom': '開始判定'}, {'startAt': '2026-12-10T10:00', 'startFrom': ''},
                           {'startAt': '2026-12-10T12:00:30', 'startFrom': '開始判定'}, {'startAt': '2026-12-10T12:01', 'startFrom': '開始判定'}, {'startAt': '2026-12-10T12:02', 'startFrom': '開始判定'}):
                for nxt in (None, {'kind': '設備停止', 'state': '予定'}, {'kind': '設備停止', 'state': '予定', 'startFlag': {'at': 'x'}}, {'kind': '作業', 'state': '予定'}, {'kind': '設備停止', 'state': '着手'}):
                    es = [{'id': 1, 'kind': kind, 'state': state, 'lotNo': 'L1', 'actual': actual}]
                    if nxt:
                        es.append(dict(nxt, id=2, lotNo='L2'))
                    out.append((es, mins))
    return out


# ---- 予定の行へ実績と完了突合を当てる段（§9.692）---------------------------------------------------------------------------
_PE_BLANK = {'missing': None, 'complete': False, 'actual': None, 'startedAt': '', 'finishedAt': '', 'joinName': '', 'finishWhen': '', 'code': 'read', 'reason': ''}


def _pe_row(rid, lot='L1', casting='C1', material='M1', kind='作業', state='予定', parent=None, created='2026-12-10 08:00:00', saved=None, manual=None,
            flag=None, skips=None, detail=None, equipment='設備A', order=0, est=None):
    d = {'mfgMaterial': material} if detail is None else detail
    r = [None] * 26
    r[0], r[1], r[2], r[3], r[4], r[5], r[6], r[7] = rid, equipment, order, kind, lot, 'I1', casting, '題'
    r[8] = json.dumps(d, ensure_ascii=False) if isinstance(d, dict) else d
    r[10], r[11], r[18], r[15], r[16] = est, state, parent, created, created
    r[22], r[23], r[24], r[25] = saved, manual, flag, skips
    return r


def _pe_call(plan_rows, act_rows, lookups, conf):
    import copy
    looked = []

    def stub(detail, entry):
        looked.append(entry['id'])
        return copy.deepcopy(lookups.get(str(entry['id']), _PE_BLANK))

    keep = schedule_calc.actual_match.lookup, lot_identity.identity
    schedule_calc.actual_match.lookup = stub
    lot_identity.identity = lambda: lot_identity.parse(conf)
    try:
        entries, keys = schedule_calc._plan_entries(copy.deepcopy(plan_rows), schedule_calc._build_actual_index(act_rows))
    except (ValueError, TypeError, AttributeError, KeyError, IndexError):
        return 'Err'
    finally:
        schedule_calc.actual_match.lookup, lot_identity.identity = keep
    return [entries, sorted([list(k) for k in keys]), looked]


def _pe_cases():
    wt = lambda s, e=None: {'startAt': s, 'endAt': e}  # noqa: E731
    acts = {
        'none': [],
        'three': _act_rows_sets()['three'],
        'l1_done': [_act_row(1, workTime=wt('2026-12-10T08:00:00', '2026-12-10T09:00:00'), status='完了', updated_at='2026-12-10 09:00:00')],
        'l1_running': [_act_row(1, workTime=wt('2026-12-10T08:00:00'), updated_at='2026-12-10 08:30:00'),
                       _act_row(2, lot='L2', casting='C2', material='M2', workTime=wt('2026-12-10T07:00:00', '2026-12-10T07:30:00'), status='完了')],
        'wide': [_act_row(1, lot='ｌ１', casting=' ｃ１ ', material='ｍ１', workTime=wt('2026-12-10T08:00:00'))],
        'second_time': [_act_row(1, workTime=wt('2026-12-10T08:00:00', '2026-12-10T09:00:00'), status='完了', updated_at='2026-12-10 09:00:00'),
                        _act_row(2, workTime=wt('2026-12-10T13:00:00'), updated_at='2026-12-10 13:10:00')],
    }
    hit = {'missing': False, 'complete': True, 'actual': {'v': 1}, 'startedAt': '2026-12-10T08:00:00', 'finishedAt': '2026-12-10T09:30:00',
           'joinName': '突合A', 'finishWhen': 'hit', 'code': 'hit', 'reason': '当たった'}
    gone = dict(hit, missing=True, finishWhen='gone', reason='')
    gone_nodate = dict(gone, startedAt='', finishedAt=None, joinName=None)
    missing = dict(_PE_BLANK, missing=True, reason='仕掛から消えています')
    present = dict(_PE_BLANK, missing=False, reason='仕掛にあります')
    nohit_reason = {'missing': True, 'complete': False, 'actual': None}
    lookups = {
        'default': {},
        'hit': {'1': hit, '2': hit, '3': hit, '4': hit, '5': hit, '6': hit},
        'gone': {'1': gone, '2': gone_nodate, '3': gone, '4': gone_nodate, '5': gone, '6': gone},
        'missing': {'1': missing, '2': present, '3': missing, '4': nohit_reason, '5': missing, '6': present},
    }
    saved_new = json.dumps({'values': {'a': 1}, 'finishedAt': '2026-12-10T10:00:00', 'startedAt': '2026-12-10T09:00:00', 'joinName': 'J', 'finishWhen': 'hit'})
    saved_old = json.dumps({'x': 1})
    plans = {
        'plain': [_pe_row(1), _pe_row(2, lot='L2', casting='C2', material='M2')],
        'reverse': [_pe_row(1, lot='L2', casting='C2', material='M2', created='2026-12-10 06:00:00'), _pe_row(2, created='2026-12-10 06:00:00')],
        'states': [_pe_row(1, state='完了'), _pe_row(2, state='取消', lot='L2', casting='C2', material='M2'), _pe_row(3, state='着手', lot='L3', casting='C3', material='M3'), _pe_row(4, state=None, lot='L4')],
        'kinds': [_pe_row(1, kind='設備停止', detail={}), _pe_row(2, kind='コメント', detail={}), _pe_row(3, kind='枠', detail={'frameDate': '2026-12-10'}), _pe_row(4)],
        'children': [_pe_row(1), _pe_row(2, parent=1), _pe_row(3, parent=1, lot='L2', casting='C2', material='M2')],
        'saved': [_pe_row(1, saved=saved_new), _pe_row(2, saved=saved_old, lot='L2', casting='C2', material='M2'), _pe_row(3, saved='{', lot='L3'), _pe_row(4, saved='{}')],
        'manual': [_pe_row(1, manual=json.dumps({'startAt': '2026-12-10T08:00', 'endAt': '2026-12-10T09:00'})), _pe_row(2, manual='{', lot='L9'),
                   _pe_row(3, lot='L3', manual=json.dumps({'startAt': '2026-12-10T08:00'}))],
        'flag': [_pe_row(1, flag=json.dumps({'at': '2026-12-10T08:05:00', 'by': 'u', 'pc': 'p'})), _pe_row(2, lot='L2', casting='C2', material='M2', flag=json.dumps({'at': '2026-12-10T08:05:00'})),
                 _pe_row(3, kind='設備停止', detail={}, flag=json.dumps({'at': '2026-12-10T08:05:00'})), _pe_row(4, flag='x')],
        'skips': [_pe_row(1, skips=json.dumps([{'stopId': 3, 'prevId': 1}])), _pe_row(2, skips='[]'), _pe_row(3, skips='bad', lot='L3')],
        'missing_key': [_pe_row(1, lot=''), _pe_row(2, casting=None), _pe_row(3, material=''), _pe_row(4, detail={}), _pe_row(5, detail={'lotNo': 'L1', 'castingNo': 'C1', 'mfgMaterial': 'M1'})],
        'dup_key': [_pe_row(1, created='2026-12-10 07:00:00'), _pe_row(2, created='2026-12-10 12:00:00'), _pe_row(3, created='2026-12-10 08:30:00')],
        'wide': [_pe_row(1, lot='ｌ１', casting='ｃ１', material='ｍ１'), _pe_row(2, lot=' L1 ', casting='C1', material='M1')],
        'detail_keys': [_pe_row(1, detail={'mfgMaterial': 'M1', 'lotNo': 'L1', 'extra': 5}), _pe_row(2, detail={'mfgMaterial': 'M1', 'castingNo': 'C1', 'lotNo': 'L7'}), _pe_row(3, detail={})],
    }
    out = []
    for pn, pr in plans.items():
        for an, ar in acts.items():
            for ln, lk in lookups.items():
                out.append(('plan_entries', [pr, ar, lk, {'keys': ['lotNo'], 'pass': []}], _pe_call))
    for conf in ({'keys': ['lotNo', 'castingNo'], 'pass': ['mfgMaterial']}, {}, {'keys': ['equipment'], 'pass': []}):
        for pn in ('plain', 'detail_keys', 'dup_key'):
            out.append(('plan_entries', [plans[pn], acts['three'], lookups['hit'], conf], _pe_call))
    import random
    rnd = random.Random(21)
    for i in range(160):
        rows = []
        for j in range(rnd.randint(1, 6)):
            rows.append(_pe_row(j + 1, lot=rnd.choice(['L1', 'L2', 'ｌ１', '', 'L3']), casting=rnd.choice(['C1', 'C2', None]), material=rnd.choice(['M1', 'M2', '']),
                                kind=rnd.choice(['作業', '作業', '作業', '設備停止']), state=rnd.choice(['予定', '着手', '完了', None]),
                                parent=rnd.choice([None, None, None, 1]), created=rnd.choice(['2026-12-10 07:00:00', '2026-12-10 12:00:00', '', None]),
                                saved=rnd.choice([None, None, saved_new, saved_old]), manual=rnd.choice([None, None, json.dumps({'startAt': '2026-12-10T08:00', 'endAt': '2026-12-10T09:00'})]),
                                flag=rnd.choice([None, None, json.dumps({'at': '2026-12-10T08:05:00'})])))
        out.append(('plan_entries', [rows, acts[rnd.choice(list(acts))], lookups[rnd.choice(list(lookups))], {'keys': ['lotNo'], 'pass': []}], _pe_call))
    return out


# ---- 予定を1本ずつ時刻へ置く段（§9.693）-------------------------------------------------------------------------------------
_PL_EST = {'source': 'stub', 'low': None, 'high': None, 'sigmaLog': None, 'base': None, 'factors': []}


def _pl_e(eid, kind='作業', state='予定', parent=None, fixed=None, actual=None, detail=None, unplanned=False, missing=None):
    e = {'id': eid, 'kind': kind, 'state': state, 'parentId': parent, 'fixedStart': fixed, 'actual': actual, 'detail': detail, 'unplanned': unplanned}
    if missing is not None:
        e['missingReason'] = missing
    return e


def _pl_call(entries, spec_cal, glob_cal, spec_shift, glob_shift, now, mins):
    import copy
    entries = copy.deepcopy(entries)
    now_dt = datetime.datetime.fromisoformat(now)

    def est(mc, equipment, e, memo=None):
        m = 0.0 if e['kind'] in ('コメント', '枠') else float(mins.get(str(e['id']), 30.0))
        return dict(_PL_EST, minutes=m)

    keep = schedule_calc.resolve_estimate
    schedule_calc.resolve_estimate = est
    try:
        active = [e for e in entries if e['state'] not in schedule_calc.PLAN_TERMINAL_STATES]
        timeline = schedule_calc.SlotTimeline(spec_cal, glob_cal, now_dt.date())
        warnings = []
        anchor, note, ongoing = schedule_calc._plan_anchor(active, now_dt, timeline, warnings)
        placer = schedule_calc._Placer(None, '設備A', now_dt, timeline, spec_shift, glob_shift, {}, warnings, anchor, ongoing)
        for e in entries:
            placer.place(e)
    except (ValueError, TypeError, AttributeError, KeyError):
        return 'Err'
    finally:
        schedule_calc.resolve_estimate = keep
    return [entries, warnings, _cal_iso(anchor), note, [i for i, e in enumerate(entries) if id(e) in ongoing], timeline.days, timeline.grown]


def _ex_call(plan_rows, act_rows, lookups, conf, cals, shifts, now, mins, history, hours, unplanned, run_mode, lf):
    """予定の展開の全体（§9.694）。DB・共有を読む物（カレンダー・勤務・見積・突合・運用モード・換算係数）は表の値へ差し替える。"""
    import copy
    now_dt = datetime.datetime.fromisoformat(now)
    looked = []

    def stub_lookup(detail, entry):
        looked.append(entry['id'])
        return copy.deepcopy(lookups.get(str(entry['id']), _PE_BLANK))

    def est(mc, equipment, e, memo=None):
        m = 0.0 if e['kind'] in ('コメント', '枠') else float(mins.get(str(e['id']), 30.0))
        return dict(_PL_EST, minutes=m)

    keep = (schedule_calc.actual_match.lookup, lot_identity.identity, schedule_calc.resolve_estimate, schedule_calc.read_equipment_run_mode,
            schedule_calc.load_factor.get_model, schedule_calc.sr.calendar_rows, schedule_calc.sr.shift_rows)
    schedule_calc.actual_match.lookup = stub_lookup
    lot_identity.identity = lambda: lot_identity.parse(conf)
    schedule_calc.resolve_estimate = est
    schedule_calc.read_equipment_run_mode = lambda mc, eq: run_mode
    schedule_calc.load_factor.get_model = lambda eq: copy.deepcopy(lf)
    schedule_calc.sr.calendar_rows = lambda mc, eq: cals[0] if eq else cals[1]
    schedule_calc.sr.shift_rows = lambda mc, eq: shifts[0] if eq else shifts[1]
    try:
        res = schedule_calc._expand_plan_with(None, None, '設備A', now_dt, copy.deepcopy(plan_rows), history_hours=hours, include_unplanned=unplanned,
                                              actual_index=schedule_calc._build_actual_index(act_rows), history=history)
    except (ValueError, TypeError, AttributeError, KeyError, IndexError):
        return 'Err'
    finally:
        (schedule_calc.actual_match.lookup, lot_identity.identity, schedule_calc.resolve_estimate, schedule_calc.read_equipment_run_mode,
         schedule_calc.load_factor.get_model, schedule_calc.sr.calendar_rows, schedule_calc.sr.shift_rows) = keep
    for e in res['entries']:   # 保存の時刻（`at`）は現在時刻なので外す（`_se_run` と同じ）
        for k in ('manual', 'stopTimesToSave'):
            if isinstance(e.get(k), dict):
                e[k].pop('at', None)
    return [res, looked]


def _pl_note(entries):
    return schedule_calc._finish_join_missing_note(entries)


def _pl_cases():
    sets = _cal_sets()
    shifts = [[1, '', '1直', '07:00', '15:00', 0, 1, 0], [2, '', '2直', '15:00', '23:00', 1, 1, 0], [3, '', '3直', '23:00', '07:00', 2, 1, -1]]
    nows = ['2026-12-10T10:23:17', '2026-12-10T08:00:00', '2026-12-10T16:59:30', '2026-12-10T23:30:00', '2026-12-12T11:02:00', '2026-12-13T09:00:00', '2026-12-10T12:00:00', '2026-12-10T07:58:00']
    on = {'startAt': '2026-12-10T09:00:00'}
    scen = {
        'simple': ([_pl_e(1), _pl_e(2), _pl_e(3)], {'1': 30, '2': 120.5, '3': 500}),
        'comment_frame': ([_pl_e(1), _pl_e(2, kind='コメント'), _pl_e(3, kind='枠', detail={'frameDate': '2026-12-11'}), _pl_e(4),
                           _pl_e(5, kind='枠', detail={'frameDate': '2026-12-10', 'frameShift': '2直'}), _pl_e(6, kind='枠', detail={'frameDate': 'bad'}), _pl_e(7, kind='枠', detail=None), _pl_e(8, kind='コメント')], {'1': 45, '4': 60}),
        'ongoing': ([_pl_e(1, state='着手', actual=on), _pl_e(2), _pl_e(3, kind='設備停止', state='着手', actual={'startAt': '2026-12-10T09:30:00'}), _pl_e(4)], {'1': 20, '3': 90, '2': 15.25}),
        'ongoing_over': ([_pl_e(1, state='着手', actual={'startAt': '2026-12-10T05:00:00'}), _pl_e(2, state='着手', actual={'startAt': '2026-12-10T06:00:00'}), _pl_e(3)], {'1': 20, '2': 400}),
        'started_no_time': ([_pl_e(1, state='着手', actual={'startAt': None}), _pl_e(2, state='着手', actual={}), _pl_e(3, state='着手'), _pl_e(4)], {}),
        'bad_start': ([_pl_e(1, state='着手', actual={'startAt': 'zz'}), _pl_e(2)], {}),
        'fixed': ([_pl_e(1, fixed='2026-12-10T15:00:00'), _pl_e(2), _pl_e(3, fixed='2026-12-10T09:00:00'), _pl_e(4, fixed='bad'), _pl_e(5, fixed='2026-12-11T08:00:00'), _pl_e(6)], {'1': 60, '2': 90, '3': 30}),
        'children': ([_pl_e(1), _pl_e(2, parent=1), _pl_e(3, parent=1), _pl_e(4, state='完了'), _pl_e(5, state='取消'), _pl_e(6), _pl_e(7, state='着手', parent=1, actual=on)], {'1': 40, '6': 50}),
        'long': ([_pl_e(1), _pl_e(2), _pl_e(3)], {'1': 2000, '2': 100000, '3': 30}),
        'huge': ([_pl_e(1), _pl_e(2), _pl_e(3, kind='枠', detail={'frameDate': '2026-12-12'}), _pl_e(4, kind='コメント')], {'1': 5000000, '2': 10}),
        'unplanned': ([_pl_e(1, unplanned=True), _pl_e(2, state='着手', unplanned=True, actual=on), _pl_e(3)], {'1': 25, '2': 25}),
        'zero_neg': ([_pl_e(1), _pl_e(2), _pl_e(3)], {'1': 0, '2': 0.04, '3': 479.999}),
        'frame_far': ([_pl_e(1, kind='枠', detail={'frameDate': '2031-12-10', 'frameShift': '1直'}), _pl_e(2), _pl_e(3, kind='枠', detail={'frameDate': '2026-12-10'}), _pl_e(4)], {}),
        'empty': ([], {}),
    }
    out = []
    cal_names = ('spec_weekdays', 'glob_weekdays', 'night', 'two_bands', 'dated', 'all_off', 'twenty_four', 'empty', 'monday_only', 'touching')
    for si, (sname, (ents, mins)) in enumerate(scen.items()):
        for ci, cname in enumerate(cal_names):
            sp, gl = sets[cname]
            for ni, now in enumerate(nows):
                if (si + ci + ni) % 3 and ni > 1:
                    continue
                shf = [([], shifts), (shifts[:1], shifts), ([], [])][(si + ci + ni) % 3]
                out.append(('place_all', [ents, sp, gl, shf[0], shf[1], now, mins], _pl_call))
    # 境目の問い（枠の時刻が起点とちょうど同じ・打ち切りの後の着手中・着手中の後の申し送り）
    w = _cal_row
    short_day = ([w('曜日', d, start='08:00', end='15:00') for d in range(1, 6)], [])
    out.append(('place_all', [[_pl_e(1), _pl_e(2, kind='枠', detail={'frameDate': '2026-12-10', 'frameShift': '2直'}), _pl_e(3)], short_day[0], [], [], shifts,
                              '2026-12-10T08:00:00', {'1': 420, '3': 10}], _pl_call))
    weekdays = sets['spec_weekdays']
    out.append(('place_all', [[_pl_e(1, fixed='2035-01-01T09:00:00'), _pl_e(2, state='着手', actual=on), _pl_e(3), _pl_e(4, kind='コメント')], weekdays[0], weekdays[1], [], shifts,
                              '2026-12-10T10:00:00', {}], _pl_call))
    for now in ('2026-12-10T23:30:00', '2026-12-10T10:00:00', '2026-12-12T11:00:00'):
        out.append(('place_all', [[_pl_e(1, state='着手', actual=on), _pl_e(2, kind='コメント'), _pl_e(3), _pl_e(4, kind='枠', detail={'frameDate': '2026-12-11'})],
                                  weekdays[0], weekdays[1], [], shifts, now, {}], _pl_call))
    # 完了突合が無いことの注意（1回だけ言う）
    out.append(('finish_join_missing_note', [[]], _pl_note))
    for miss in (None, '', '完了突合の設定がありません（マスタ管理…）', '別の理由', 5):
        for kind, state, parent in (('作業', '予定', None), ('設備停止', '予定', None), ('作業', '完了', None), ('作業', '予定', 1), ('作業', '着手', None)):
            out.append(('finish_join_missing_note', [[_pl_e(1), _pl_e(2, kind=kind, state=state, parent=parent, missing=miss)]], _pl_note))
    return out


def _ex_cases():
    """予定の展開の全体（§9.694）。段ごとの表で見ていない「段のつなぎ方」（順序・警告の並び・履歴・運用モード・換算係数）を見る。"""
    sets = _cal_sets()
    shifts = [[1, '', '1直', '07:00', '15:00', 0, 1, 0], [2, '', '2直', '15:00', '23:00', 1, 1, 0], [3, '', '3直', '23:00', '07:00', 2, 1, -1]]
    wt = lambda s, e=None: {'startAt': s, 'endAt': e}  # noqa: E731
    acts = {
        'none': [],
        'run': [_act_row(1, workTime=wt('2026-12-10T08:00:00'), updated_at='2026-12-10 08:30:00')],
        'mixed': _un_rows() + [_act_row(30, lot='L1', workTime=wt('2026-12-10T06:00:00', '2026-12-10T07:30:00'), status='完了', updated_at='2026-12-10 07:30:00')],
        'plain': _act_rows_sets()['three'],
    }
    hit = {'missing': False, 'complete': True, 'actual': {'v': 1}, 'startedAt': '2026-12-10T06:00:00', 'finishedAt': '2026-12-10T07:30:00',
           'joinName': '突合A', 'finishWhen': 'hit', 'code': 'hit', 'reason': '当たった'}
    gone = dict(hit, missing=True, finishWhen='gone')
    missing = dict(_PE_BLANK, missing=None, reason='完了突合の設定がありません（マスタ管理…）')
    lookups = {'none': {}, 'hit': {'1': hit, '2': hit, '3': hit}, 'gone': {'1': gone, '2': gone, '3': gone}, 'missing': {'1': missing, '2': missing, '3': missing}}
    saved = json.dumps({'values': {'a': 1}, 'finishedAt': '2026-12-10T10:00:00', 'startedAt': '2026-12-10T09:00:00', 'joinName': 'J', 'finishWhen': 'hit'})
    plans = {
        'plain': [_pe_row(1), _pe_row(2, lot='L2', casting='C2', material='M2'), _pe_row(3, lot='L3', casting='C3', material='M3')],
        'stops': [_pe_row(1, kind='設備停止', detail={}), _pe_row(2), _pe_row(3, kind='設備停止', detail={}), _pe_row(4, lot='L4', casting='C4', material='M4')],
        'children': [_pe_row(1), _pe_row(2, parent=1), _pe_row(3, parent=1, lot='L2', casting='C2', material='M2'), _pe_row(4, lot='L9')],
        'frames': [_pe_row(1, kind='枠', detail={'frameDate': '2026-12-11'}), _pe_row(2, kind='コメント', detail={}), _pe_row(3), _pe_row(4, state='完了', saved=saved)],
        'started': [_pe_row(1, state='着手', flag=json.dumps({'at': '2026-12-10T08:05:00'})), _pe_row(2), _pe_row(3, kind='設備停止', detail={}, flag=json.dumps({'at': '2026-12-10T09:00:00'}))],
        'empty': [],
    }
    lf_models = {'none': None, 'one': {'basis': 'ratio', 'n': 12, 'sigmaLog': 0.123456, 'calculatedAt': '2026-12-01T00:00:00'}, 'nosigma': {'basis': 'x', 'n': 3, 'sigmaLog': None, 'calculatedAt': None}}
    mins = {'1': 30, '2': 90, '3': 45, '4': 600}
    nows = ['2026-12-10T10:23:17', '2026-12-10T08:00:00', '2026-12-10T23:30:00', '2026-12-12T11:02:00']
    cal_names = ('spec_weekdays', 'glob_weekdays', 'night', 'two_bands', 'all_off')
    hist = [None, 'all', 'shift', 'today', 'h4', 'bad', 'd3']
    out = []
    k = 0
    for pn, pr in plans.items():
        for an, ar in acts.items():
            for ln, lk in lookups.items():
                for ci, cname in enumerate(cal_names):
                    for ni, now in enumerate(nows):
                        k += 1
                        if (k + ci + ni) % 9:
                            continue
                        spc, glc = sets[cname]
                        shf = [(shifts, []), ([], shifts), ([], [])][k % 3]
                        out.append(('expand_plan', [pr, ar, lk, {'keys': ['lotNo'], 'pass': []}, [spc, glc], [shf[0], shf[1]], now, mins, hist[k % len(hist)], 8.0,
                                                    k % 4 != 0, ['normal', 'strict', ''][k % 3], list(lf_models.values())[k % 3]], _ex_call))
    # 運用モードと換算係数と履歴の全部の組（材料は固定）
    spc, glc = sets['spec_weekdays']
    for rm in ('normal', 'strict', '', None):
        for lfn, lf in lf_models.items():
            for h in hist:
                for unp in (True, False):
                    out.append(('expand_plan', [plans['stops'], acts['mixed'], lookups['none'], {'keys': ['lotNo'], 'pass': []}, [spc, glc], [shifts, []], '2026-12-10T10:23:17', mins, h, 8.0, unp, rm, lf], _ex_call))
    # 「完了突合が無い」注意と、置き方の警告（稼働帯が尽きる・読めない固定開始）が同時に出る並び（警告の順）
    for cname in ('spec_weekdays', 'all_off', 'two_bands'):
        spc, glc = sets[cname]
        for pn in ('plain', 'stops', 'children'):
            for mn in ({'1': 100000, '2': 100000, '3': 30}, mins):
                out.append(('expand_plan', [plans[pn], acts['none'], lookups['missing'], {'keys': ['lotNo'], 'pass': []}, [spc, glc], [shifts, []], '2026-12-10T10:23:17', mn, 'd3', 8.0, True, 'strict', lf_models['one']], _ex_call))
    return out


def _es_call(rows, stops, works):
    """予定1本の見積の解決（§9.695）。設備停止マスタと換算係数モデルは表の値へ差し替える。1回の展開と同じく控え（memo）を共有する。"""
    import copy
    stop_calls, work_calls = [], []

    def stop(c, eq, title):
        stop_calls.append(title)
        return stops.get(title)

    def work(c, eq, detail, memo=None):
        work_calls.append(copy.deepcopy(detail))
        return copy.deepcopy(works.get(str(detail.get('w')), {'minutes': 77.0}))

    keep = schedule_calc.sr.stop_reason_standard_minutes, schedule_calc.load_factor.estimate_work
    schedule_calc.sr.stop_reason_standard_minutes, schedule_calc.load_factor.estimate_work = stop, work
    memo = {}
    try:
        out = [schedule_calc.resolve_estimate(None, '設備A', copy.deepcopy(r), memo=memo) for r in rows]
    except (ValueError, TypeError, AttributeError, KeyError):
        return 'Err'
    finally:
        schedule_calc.sr.stop_reason_standard_minutes, schedule_calc.load_factor.estimate_work = keep
    return [out, stop_calls, work_calls]


def _es_cases():
    stops = {'S1': 15, 'S2': 0, 'S3': 42.5, '': 9}
    works = {
        'eq': {'minutes': 31.5, 'basis': 'equipment', 'low': 20.0, 'high': 40.0, 'sigmaLog': 0.2, 'base': 30.0, 'factors': [{'k': 1}]},
        'pooled': {'minutes': 50.0, 'basis': 'pooled', 'low': None, 'high': None, 'sigmaLog': None, 'base': None, 'factors': None},
        'std': {'minutes': 60.0, 'basis': 'equipment-standard', 'factors': []},
        'other': {'minutes': 120.0, 'basis': 'none'},
        'nobasis': {'minutes': 88.0, 'factors': [1, 2]},
    }
    base = [
        {'kind': '作業', 'estimateMinutes': 12, 'detail': {'w': 'eq'}},
        {'kind': '作業', 'estimateMinutes': 0, 'detail': {'w': 'eq'}},
        {'kind': '作業', 'estimateMinutes': 2.5},
        {'kind': '作業', 'estimateMinutes': '45'},
        {'kind': '作業', 'estimateMinutes': 'abc'},
        {'kind': '作業', 'estimateMinutes': True},
        {'kind': '作業', 'estimateMinutes': [1]},
        {'kind': 'コメント', 'estimateMinutes': 5},
        {'kind': 'コメント'},
        {'kind': '枠', 'estimateMinutes': None},
        {'kind': '枠'},
        {'kind': '設備停止', 'title': 'S1'},
        {'kind': '設備停止', 'title': 'S2'},
        {'kind': '設備停止', 'title': 'S3'},
        {'kind': '設備停止', 'title': 'none'},
        {'kind': '設備停止', 'title': ''},
        {'kind': '設備停止', 'title': None},
        {'kind': '設備停止'},
        {'kind': '設備停止', 'title': 'S1', 'estimateMinutes': 3},
        {'kind': '作業', 'detail': {'w': 'eq'}},
        {'kind': '作業', 'detail': {'w': 'pooled'}},
        {'kind': '作業', 'detail': {'w': 'std'}},
        {'kind': '作業', 'detail': {'w': 'other'}},
        {'kind': '作業', 'detail': {'w': 'nobasis'}},
        {'kind': '作業', 'detail': {'w': 'unknown'}},
        {'kind': '作業', 'detail': None},
        {'kind': '作業', 'detail': {}},
        {'kind': '作業'},
        {'kind': '不明', 'detail': {'w': 'eq'}},
        {'title': 'S1'},
    ]
    out = [('resolve_estimate', [[r], stops, works], _es_call) for r in base]
    # 控え: 同じ停止内容は1回しか引かない・無い答え（None）も控える
    out.append(('resolve_estimate', [[{'kind': '設備停止', 'title': t} for t in ('S1', 'S1', 'none', 'none', 'S2', 'S1', '')], stops, works], _es_call))
    out.append(('resolve_estimate', [base[11:19] + base[11:19], stops, works], _es_call))
    out.append(('resolve_estimate', [[], stops, works], _es_call))
    return out


def _sr_db(rows, ddl_fn, cols, table):
    """表の中身（`rows`＝列の並びの値の組・`None` なら表なし）を持つ作業用の SQLite（メモリ）を作る。DDL は製品の `ensure_*` が作る。"""
    import sqlite3
    c = sqlite3.connect(':memory:')
    if rows is not None:
        ddl_fn(c)
        for r in rows:
            c.execute('INSERT INTO [%s] (%s) VALUES (%s)' % (table, ','.join('[%s]' % x for x in cols), ','.join('?' * len(cols))), r)
        c.commit()
    return c


_SR_CAL_COLS = ['カレンダーID', '設備名', '区分', '曜日', '日付', '稼働', '開始時刻', '終了時刻', '表示順', '有効']
_SR_STOP_COLS = ['設備名', '名称', '標準所要分', '有効']


def _cfg():
    # 表だけ素の SQL で作る（書き手は Rust・§9.751。製品の`ensure_*`は Python に無い）
    import os, sys
    here = os.path.dirname(os.path.abspath(__file__))
    if here not in sys.path:
        sys.path.insert(0, here)
    import cfg_tables
    return cfg_tables


def _sr_calendar(rows, equipment):
    from backend.repositories import schedule_repo as sr
    c = _sr_db(rows, _cfg().make_calendar, _SR_CAL_COLS, '稼働カレンダーマスタ')
    return sr.calendar_rows(c, equipment)


def _sr_stop_ddl(c):
    # 書き手は Rust（§9.750）。読む側の試験なので、表だけ素の SQL で作る（製品の`ensure_*`は Python に無い）。
    c.execute('CREATE TABLE [設備停止マスタ] ([停止理由ID] INTEGER PRIMARY KEY AUTOINCREMENT, [設備名] TEXT, [分類] TEXT, [名称] TEXT, '
              '[標準所要分] REAL, [色キー] TEXT, [連携機能] TEXT, [表示順] INTEGER, [有効] INTEGER, '
              '[登録者ID] TEXT, [更新者ID] TEXT, [登録日時] DATETIME, [更新日時] DATETIME)')


def _sr_stop(rows, equipment, name):
    from backend.repositories import schedule_repo as sr
    c = _sr_db(rows, _sr_stop_ddl, _SR_STOP_COLS, '設備停止マスタ')
    return sr.stop_reason_standard_minutes(c, equipment, name)


def _sr_stop_matches(stored, equipment):
    from backend.repositories import schedule_repo as sr
    return sr.stop_equipment_matches(stored, equipment)


def _sr_shift_db(db):
    import sqlite3
    c = sqlite3.connect(':memory:')
    if db is not None:
        _cfg().make_shift(c)
        for t, cols, rows in (('勤務体系マスタ', ['勤務体系ID', '適用設備', '名称', '表示順', '有効'], db['patterns']),
                              ('勤務区分マスタ', ['勤務区分ID', '勤務体系ID', '名称', '開始時刻', '終了時刻', '表示順', '有効', '日付補正'], db['segments']),
                              ('勤務体系設備マスタ', ['勤務体系ID', '設備名'], db['assigns'])):
            for r in rows:
                c.execute('INSERT INTO [%s] (%s) VALUES (%s)' % (t, ','.join('[%s]' % x for x in cols), ','.join('?' * len(cols))), r)
        c.commit()
    return c


def _sr_shift(db, equipment):
    from backend.repositories import schedule_repo as sr
    return sr.shift_rows(_sr_shift_db(db), equipment)


def _sr_offset(start, end, raw):
    from backend.repositories import schedule_repo as sr
    return sr.segment_day_offset(start, end, raw)


def _sr_shift_cases():
    out = []
    db = {
        'patterns': [[1, '', '日勤', 0, 1], [2, '', '交替', 1, 1], [3, '', '無効', 2, 0], [4, '', '設備専用', 3, 1], [5, '', '空の体系', 4, 1], [6, '', '二つ目', 0, None], [7, '', '', 5, 1], [8, '', '無効先頭', -1, 0]],
        'segments': [[1, 1, '日勤', '08:15', '17:05', 0, 1, None], [2, 2, '1直', '07:00', '15:00', 0, 1, None], [3, 2, '2直', '15:00', '23:00', 1, 1, 0],
                     [4, 2, '3直', '23:00', '07:00', 2, 1, None], [5, 2, '外した直', '07:00', '08:00', 3, 0, None], [6, 4, '専用1', '09:00', '18:00', 0, 1, None],
                     [7, 4, '専用夜', '22:20', '06:45', 1, 1, 3], [8, 6, '二つ目の直', '06:00', '14:00', 0, 1, None], [9, 4, '夜2', '21:00', '05:00', 2, 1, 99],
                     [10, 4, '夜3', '20:00', '04:00', 3, 1, -99], [11, 4, '夜4', '19:00', '03:00', 4, 1, 'x'], [12, 4, '夜5', '18:00', '02:00', 5, 1, '2'], [13, 4, '夜6', '17:00', '01:00', 6, 1, ''], [14, 8, '幻', '01:00', '02:00', 0, 1, None]],
        'assigns': [[4, '設備A'], [4, '設備B'], [2, '設備C'], [6, ' 設備ａ '], [4, ''], [4, None], [5, '設備D'], [1, '設備Z'], [8, '設備A']],
    }
    for eq in ('', None, '設備A', '設備Ａ', ' 設備a ', '設備B', '設備C', '設備D', '設備Z', '無い設備', 0):
        out.append(('shift_rows', [db, eq], _sr_shift))
        out.append(('shift_rows', [dict(db, assigns=[]), eq], _sr_shift))
        out.append(('shift_rows', [dict(db, patterns=[]), eq], _sr_shift))
    out.append(('shift_rows', [None, '設備A'], _sr_shift))
    out.append(('shift_rows', [None, ''], _sr_shift))
    for start, end in (('22:00', '06:00'), ('08:00', '17:00'), ('08:00', '08:00'), ('00:00', '00:00'), ('7:5', '7:4'), ('x', '06:00'), ('22:00', None), (None, None), ('23:59', '00:00'), (' 22:00 ', ' 06:00 '), ('22', '06')):
        for raw in (None, '', 0, 1, -1, 7, 8, -8, 99, '3', ' 3 ', '-2', 'x', 2.9, -2.9, True, '1.5', []):
            out.append(('segment_day_offset', [start, end, raw], _sr_offset))
    return out


_SR_PLAN_FULL = ('CREATE TABLE [作業予定] ([予定ID] INTEGER PRIMARY KEY AUTOINCREMENT, [設備名] TEXT, [表示順] INTEGER, [種別] TEXT, [ロット番号] TEXT, [検査番号] TEXT, [鋳造番号] TEXT, [予定名称] TEXT, [明細JSON] TEXT, '
                 '[固定開始日時] TEXT, [見積分] REAL, [状態] TEXT, [実績測定ID] TEXT, [備考] TEXT, [有効] INTEGER, [登録者ID] TEXT, [更新者ID] TEXT, [登録日時] DATETIME, [更新日時] DATETIME, [親予定ID] INTEGER, '
                 '[登録端末名] TEXT, [更新端末名] TEXT, [操作ID] TEXT, [実績JSON] TEXT, [手入力実績JSON] TEXT, [開始判定JSON] TEXT, [停止見送りJSON] TEXT)')
_SR_PLAN_OLD = ('CREATE TABLE [作業予定] ([予定ID] INTEGER PRIMARY KEY AUTOINCREMENT, [設備名] TEXT, [表示順] INTEGER, [種別] TEXT, [ロット番号] TEXT, [検査番号] TEXT, [鋳造番号] TEXT, [予定名称] TEXT, [明細JSON] TEXT, '
                '[固定開始日時] TEXT, [見積分] REAL, [状態] TEXT, [実績測定ID] TEXT, [備考] TEXT, [有効] INTEGER, [登録者ID] TEXT, [更新者ID] TEXT, [登録日時] DATETIME, [更新日時] DATETIME)')


def _sr_plan(ddl, cols, rows, equipment, inactive):
    import sqlite3
    from backend.repositories import schedule_repo as sr
    c = sqlite3.connect(':memory:')
    if ddl:
        c.execute(ddl)
        for r in rows:
            c.execute('INSERT INTO [作業予定] (%s) VALUES (%s)' % (','.join('[%s]' % x for x in cols), ','.join('?' * len(cols))), r)
        c.commit()
    return sr.plan_rows(c, equipment, inactive)


def _sr_plan_cases():
    full_cols = ['設備名', '表示順', '種別', 'ロット番号', '有効', '親予定ID', '明細JSON', '見積分', '状態', '登録日時', '手入力実績JSON', '停止見送りJSON']
    rows = [['設備A', 1, '作業', 'L1', 1, None, '{"mfgMaterial": "M1"}', 30.5, '予定', '2026-12-10 08:00:00', None, None], ['設備A', 1, '作業', 'L1-1', 1, 1, '{}', None, '予定', '2026-12-10 08:00:00', None, None],
            ['設備A', 0, '設備停止', None, 1, None, '{}', 15, '予定', None, '{"startAt": "x"}', '[]'], [' 設備ａ ', 2, '作業', 'L2', None, None, None, None, None, None, None, None],
            ['設備A', 3, '作業', 'L3', 0, None, '{}', None, '完了', None, None, None], ['設備B', 1, 'コメント', None, 1, None, '{}', None, '予定', None, None, None], ['', 1, '枠', None, 1, None, '{}', None, '予定', None, None, None],
            [None, 5, '作業', 'L9', 1, None, '{}', None, '予定', None, None, None], ['設備A', 1, '作業', 'L0', 1, None, '{}', None, '予定', None, None, None]]
    out = []
    for eq in ('設備A', '設備Ａ', ' 設備a ', '設備B', '', None, '無い設備', 0):
        for inactive in (False, True):
            out.append(('plan_rows', [_SR_PLAN_FULL, full_cols, rows, eq, inactive], _sr_plan))
    old_cols = ['設備名', '表示順', '種別', 'ロット番号', '有効', '明細JSON', '状態']
    old_rows = [[r[0], r[1], r[2], r[3], r[4], r[6], r[8]] for r in rows]
    for eq in ('設備A', '', None):
        out.append(('plan_rows', [_SR_PLAN_OLD, old_cols, old_rows, eq, False]))
        out[-1] = ('plan_rows', out[-1][1], _sr_plan)
    out.append(('plan_rows', ['', [], [], '設備A', False], _sr_plan))
    out.append(('plan_rows', [_SR_PLAN_FULL, full_cols, [], '設備A', False], _sr_plan))
    return out


_SR_EQ_FULL = 'CREATE TABLE [設備マスタ] ([設備ID] INTEGER PRIMARY KEY AUTOINCREMENT, [設備名] TEXT, [有効] INTEGER, [標準時間分] REAL, [運用モード] TEXT)'
_SR_EQ_NOACT = 'CREATE TABLE [設備マスタ] ([設備ID] INTEGER, [設備名] TEXT, [標準時間分] REAL, [運用モード] TEXT)'
_SR_EQ_NOCOL = 'CREATE TABLE [設備マスタ] ([設備ID] INTEGER, [設備名] TEXT, [有効] INTEGER)'


def _sr_eq(fun, ddl, cols, rows, equipment):
    import sqlite3
    from backend.repositories import master_repo as mr
    c = sqlite3.connect(':memory:')
    if ddl:
        c.execute(ddl)
        for r in rows:
            c.execute('INSERT INTO [設備マスタ] (%s) VALUES (%s)' % (','.join('[%s]' % x for x in cols), ','.join('?' * len(cols))), r)
        c.commit()
    f = mr.read_equipment_standard_minutes if fun == 'equipment_standard_minutes' else mr.read_equipment_run_mode
    return f(c, equipment)


def _sr_eq_cases():
    cols = ['設備名', '有効', '標準時間分', '運用モード']
    out = []
    for fun in ('equipment_standard_minutes', 'equipment_run_mode'):
        def add(ddl, cc, rows, eq):
            out.append((fun, [ddl, cc, rows, eq], lambda d, c_, r, e, _f=fun: _sr_eq(_f, d, c_, r, e)))
        vals = [30.5, 0, -5, 1500, 1440, 0.04, 0.05, 0.15, 12.25, 100, None, 'abc', ' 45 ', '1_0', '１２', 'inf', 'nan', '1e2', '', 'strict', '厳密', 'normal', '通常', ' strict ', 'STRICT', 'x', 1, 0.0, '0']
        for v in vals:
            add(_SR_EQ_FULL, cols, [['設備A', 1, v, v]], '設備A')
        base = [['設備A', 0, 11, 'strict'], [' 設備ａ ', 1, 22, '厳密'], ['設備A', 1, 33, 'normal'], ['設備B', None, 44, None], ['', 1, 55, 'strict']]
        for eq in ('設備A', '設備Ａ', ' 設備a ', '設備B', '', None, '無い設備', 0):
            add(_SR_EQ_FULL, cols, base, eq)
        add(_SR_EQ_FULL, cols, [['設備A', '', 11, 'strict'], ['設備A', 1, 22, '']], '設備A')
        add(_SR_EQ_FULL, cols, [['設備A', 'x', 11, 'strict']], '設備A')
        add(_SR_EQ_FULL, cols, [['設備A', 1, None, None], ['設備A', 1, 22, 'strict']], '設備A')
        add(_SR_EQ_NOACT, ['設備名', '標準時間分', '運用モード'], [['設備A', 30, 'strict']], '設備A')
        add(_SR_EQ_NOCOL, ['設備名', '有効'], [['設備A', 1]], '設備A')
        add(_SR_EQ_FULL, cols, [], '設備A')
        add('', [], [], '設備A')
    return out


_SR_LFO = 'CREATE TABLE [負荷率上書きマスタ] ([上書きID] INTEGER PRIMARY KEY AUTOINCREMENT, [設備名] TEXT, [因子] TEXT, [水準] TEXT, [係数] REAL, [理由] TEXT, [有効] INTEGER, [登録者ID] TEXT, [更新者ID] TEXT, [登録日時] DATETIME, [更新日時] DATETIME)'


def _sr_lfo(ddl, rows, equipment):
    import sqlite3
    from backend import load_factor as lf
    c = sqlite3.connect(':memory:')
    if ddl:
        c.execute(ddl)
        for r in rows:
            c.execute('INSERT INTO [負荷率上書きマスタ] ([設備名],[因子],[水準],[係数],[有効]) VALUES (?,?,?,?,?)', r)
        c.commit()
    return [[k[0], k[1], float(v)] for k, v in sorted(lf.resolve_overrides(c, equipment).items())]


def _sr_lfo_cases():
    out = []
    rows = [['', 'BASE', '', 100, 1], ['', 'crewSize', '2', 1.2, 1], ['', 'crewSize', '3', 1.5, None], ['', 'thickness', 'thin', 0.9, 0], ['設備A', 'crewSize', '2', 1.3, 1],
            [' 設備ａ ', 'BASE', '', 80.5, 1], ['設備B', 'BASE', '', 50, 1], ['設備A', 'width', 'wide', None, 1], ['', 'width', 'wide', 1.1, 1], [' ', 'width', 'narrow', 0.8, 1],
            ['', ' crewSize ', ' 4 ', 0, 1], ['設備A', 'crewSize', '4', 2, ''], ['', 'x', 'y', 3, 'x'], [None, 'nn', 'l', 7, 1], ['設備Ａ', 'dup', 'a', 1, 1], ['設備A ', 'dup', 'a', 2, 1], ['設備A', 'dup', ' a', 3, 1], ['設備A', 'dup2', 'a', 1, 1], ['設備A', 'dup2', ' a', 2, 1]]
    for eq in ('設備A', '設備Ａ', ' 設備a ', '設備B', '', None, '無い設備', 0):
        out.append(('resolve_overrides', [_SR_LFO, rows, eq], _sr_lfo))
    out.append(('resolve_overrides', [_SR_LFO, [], '設備A'], _sr_lfo))
    out.append(('resolve_overrides', ['', [], '設備A'], _sr_lfo))
    return out


_SR_BK_FULL = ('CREATE TABLE [Web測定バックアップ] ([記録ID] TEXT, [設備] TEXT, [ロット番号] TEXT, [検査番号] TEXT, [鋳造番号] TEXT, [状態] TEXT, [更新日時] DATETIME, [圧縮形式] TEXT, [ペイロード] TEXT, '
               '[登録者ID] TEXT, [登録端末名] TEXT, [更新者ID] TEXT, [更新端末名] TEXT, [登録日時] DATETIME, [更新時刻ISO] TEXT)')
_SR_BK_OLD = ('CREATE TABLE [Web測定バックアップ] ([記録ID] TEXT, [設備] TEXT, [ロット番号] TEXT, [検査番号] TEXT, [鋳造番号] TEXT, [状態] TEXT, [更新日時] DATETIME, [圧縮形式] TEXT, [ペイロード] TEXT)')


def _sr_backup_rows(ddl, rows):
    import os
    import sqlite3
    import tempfile
    from pathlib import Path
    from backend import db_access as da
    with tempfile.TemporaryDirectory() as d:
        p = os.path.join(d, 'r.sqlite3')
        c = sqlite3.connect(p)
        if ddl:
            c.execute(ddl)
            n = 15 if '更新時刻ISO' in ddl else 9
            for r in rows:
                c.execute('INSERT INTO [Web測定バックアップ] VALUES (%s)' % ','.join('?' * n), r[:n])
        c.commit()
        c.close()
        try:
            items, _ = da.read_backup_rows(Path(p))
        except Exception:
            return 'Err'
        return items


def _sr_merge(sources):
    from backend import db_access as da
    rows_by_name = {str(i): rows for i, (_s, rows) in enumerate(sources)}
    plan = [(('/share/' if share else '/local/') + str(i), str(i)) for i, (share, _r) in enumerate(sources)]
    old = (da.records_read_plan, da._backup_file_rows, da.RECORDS_SHARE_DIR)
    da.records_read_plan = lambda: plan
    da._backup_file_rows = lambda use: rows_by_name[str(use)]
    da.RECORDS_SHARE_DIR = '/share/'
    try:
        return da._merged_backup_rows_uncached()
    finally:
        da.records_read_plan, da._backup_file_rows, da.RECORDS_SHARE_DIR = old


def _sr_backup_cases():
    out = []
    full = [['R1', '設備A', 'L1', 'I1', 'C1', '完了', '2026-12-10 09:00:00', 'none', '{"a":1}', 'u1', 'pc1', 'u2', 'pc2', '2026-12-10 08:00:00', '2026-12-10T09:00:00'],
            ['R2', None, None, None, None, None, None, None, None, None, None, None, None, None, None],
            ['', '設備B', 'L2', '', '', '編集中', '2026-12-11 09:00:00', 'gz', 'xx', 'u', 'p', 'u', 'p', None, ''],
            ['R3', '設備A', 'L3', 'I3', 'C3', '完了', '2026-12-09 09:00:00', '', '{}', '', '', '', '', '', None],
            ['R5', '設備A', 'L5', 'I5', 'C5', '完了', '2026-12-10 09:00:00', '', '{}', '', '', '', '', '', None]]
    out.append(('backup_file_rows', [_SR_BK_FULL, full], _sr_backup_rows))
    out.append(('backup_file_rows', [_SR_BK_OLD, full], _sr_backup_rows))
    out.append(('backup_file_rows', [_SR_BK_FULL, []], _sr_backup_rows))
    base = full[0]
    for bad in (5, '', 'abc', '2026-13-40', 5.5, '2026-12-10T09:00:00.5', '2026-12-10', '2026-12-10 09:00', '2026-12-10T09:00:00.123456', ' 2026-12-10'):
        out.append(('backup_file_rows', [_SR_BK_FULL, [base[:6] + [bad] + base[7:]]], _sr_backup_rows))
        out.append(('backup_file_rows', [_SR_BK_FULL, [base[:13] + [bad] + base[14:]]], _sr_backup_rows))
    out.append(('backup_file_rows', ['', []], _sr_backup_rows))

    def r(i, u, **kw):
        d = {'id': i, 'updated_at': u, 'payload': '{}'}
        d.update(kw)
        return d
    cases = [
        [[False, [r('A', '2026-01-01'), r('B', '2026-01-02')]], [True, [r('A', '2026-01-03'), r('C', None)]]],
        [[True, [r('A', '2026-01-01'), r('B', '2026-01-02')]], [False, [r('A', '2026-01-01'), r('B', '2025-01-02')]]],
        [[False, [r('A', '2026-01-01')]], [True, [r('A', '2026-01-01')]]],
        [[False, [r('A', '2026-01-02')]], [True, [r('A', '2026-01-01')]]],
        [[False, [r('A', '2026-01-01')]], [False, [r('A', '2026-01-01')]]],
        [[True, [r('A', None)]], [False, [r('A', '')]]],
        [[False, [r('A', None)]], [True, [r('A', '')]]],
        [[True, [r('', '2026-01-01'), r('A', '2026-01-01', extra=1)]], [False, [r('A', '2026-01-02', extra=2)]]],
        [[False, [r('A', '2026-01-01'), r('A', '2026-01-02')]]],
        [[True, []], [False, []]],
        [],
    ]
    for srcs in cases:
        out.append(('merge_backup_rows', [srcs], _sr_merge))
    return out


def _lk_run(work_db, defs, via_default):
    from backend import actual_match as am
    from backend import query_join as qj

    def why(w):
        return None if w is None else am.Why(w[0], w[1], w[2])
    saved = (am.WORK_DB_KEY, am._find_right, am._in_work, am._hit_result, qj.finish_definitions)
    am.WORK_DB_KEY = 'W' if work_db else ''
    am._find_right = lambda d, ed, pr: (d['fr'][0], list(d['fr'][1]), why(d['fr'][2]))
    am._in_work = lambda d, ed, pr: (d['iw'][0], why(d['iw'][1]))
    am._hit_result = lambda d, hit, used, missing, reason: {'hit': hit, 'used': list(used), 'missing': missing, 'reason': reason, 'd': d.get('name')}
    qj.finish_definitions = lambda: defs
    try:
        return am.lookup({}, {}, None if via_default else defs)
    finally:
        am.WORK_DB_KEY, am._find_right, am._in_work, am._hit_result, qj.finish_definitions = saved


def _lk_cases():
    out = []
    frs = [[None, [], None], [{'a': 1}, ['K1', 'K2'], None], [{}, [], None], [None, [], ['鍵なし', 'keys', ['ロット', '鋳造']]], [None, [], ['ファイルなし', 'nofile', []]],
           [None, [], ['重なり', 'ambiguous', []]], [None, [], ['読めない', 'read', []]], [None, [], ['', 'keys', ['x']]], [None, [], ['別', '', ['鋳造', 'x']]], [{'b': 2}, ['K'], ['理由つき当たり', 'read', []]]]
    iws = [[True, None], [False, None], [None, ['仕掛を読めない', 'read', []]], [None, None], [None, ['鍵', 'keys', ['ロット']]], [True, ['無視', 'keys', ['z']]], [False, ['無視', 'read', []]]]
    whens = ['gone', 'hit', None, '', 'x']
    names = ['A', 'B', 'C', None, '']
    n = 0
    for w in whens:
        for fr in frs:
            for iw in iws:
                d = {'name': names[n % 5], 'finishWhen': w, 'fr': fr, 'iw': iw}
                if w is None:
                    del d['finishWhen']
                n += 1
                out.append(('lookup', [True, [d], n % 2 == 0], _lk_run))
    # 2・3定義の組（決め打ちの刻みで抜く）
    singles = [(w, fr, iw) for w in whens for fr in frs for iw in iws]
    k = 0
    for i in range(0, len(singles), 7):
        for j in range(3, len(singles), 11):
            a, b = singles[i], singles[j]
            k += 1
            if k % 4:
                continue
            ds = []
            for t, (w, fr, iw) in enumerate((a, b)):
                d = {'name': 'DEF' + str(t), 'finishWhen': w, 'fr': fr, 'iw': iw}
                ds.append(d)
            out.append(('lookup', [True, ds, k % 3 == 0], _lk_run))
    for i in range(0, len(singles), 13):
        ds = [dict(zip(('finishWhen', 'fr', 'iw'), singles[(i + 17 * t) % len(singles)]), name='T' + str(t)) for t in range(3)]
        out.append(('lookup', [True, ds, False], _lk_run))
    out.append(('lookup', [False, [{'name': 'A', 'finishWhen': 'hit', 'fr': frs[1], 'iw': iws[0]}], False], _lk_run))
    out.append(('lookup', [True, [], False], _lk_run))
    out.append(('lookup', [True, [], True], _lk_run))
    return out


def _ss_err(e):
    if not e:
        return None
    return [str(e), getattr(e, 'code', None), list(getattr(e, 'names', ()) or ())]


def _ss_index(index):
    return sorted([[list(k), v] for k, v in index.items()], key=lambda x: x[0])


def _ss_load(tables, preferred, table, key_names, want_rows):
    import os
    import sqlite3
    import tempfile
    from backend import actual_match as am
    with tempfile.TemporaryDirectory() as d:
        p = os.path.join(d, 'src.sqlite3')
        c = sqlite3.connect(p)
        for name, cols_, rows in tables:
            c.execute('CREATE TABLE [%s] (%s)' % (name, ','.join('[%s]' % x for x in cols_)))
            for r in rows:
                c.execute('INSERT INTO [%s] VALUES (%s)' % (name, ','.join('?' * len(cols_))), r)
        c.commit()
        c.close()
        saved = am._source
        am._source = lambda key, equipment: {'path': __import__('pathlib').Path(p), 'role': 'readonly', 'preferred': preferred}
        try:
            index, used, err = am._load('K', table, key_names, want_rows)
        finally:
            am._source = saved
        return [_ss_index(index), used, _ss_err(err)]


def _ss_plan_values(detail, plan_row, key_names, work):
    from backend import actual_match as am
    calls = []
    saved = am.work_row
    am.work_row = lambda d, p: (calls.append(1), work)[1]
    try:
        r = am.plan_values(detail, plan_row, key_names)
    finally:
        am.work_row = saved
    return [None if r is None else list(r), len(calls)]


def _ss_run(fun, d, detail, plan_row, spec, work):
    from backend import actual_match as am
    calls, wcalls = [], []

    def cached(key, table, names, want_rows, equipment=''):
        calls.append([key, table, list(names), want_rows, equipment])
        index = {tuple(k): v for k, v in spec['index']}
        e = spec.get('err')
        err = '' if not e else (e[0] if e[1] is None else am.Why(e[0], e[1], e[2] if len(e) > 2 else ()))
        return index, list(spec['used']), err
    saved = (am._cached, am.work_row, am.WORK_DB_KEY)
    am._cached = cached
    am.work_row = lambda dd, pp: (wcalls.append(1), work)[1]
    am.WORK_DB_KEY = 'W'
    try:
        if fun == 'in_work':
            present, why = am._in_work(d, detail, plan_row)
            r = [present, _ss_why(why)]
        else:
            hit, used, why = am._find_right(d, detail, plan_row)
            r = [hit, used, _ss_why(why)]
    finally:
        am._cached, am.work_row, am.WORK_DB_KEY = saved
    return {'r': r, 'call': calls, 'wcalls': len(wcalls)}


def _ss_why(w):
    return [str(w), getattr(w, 'code', ''), list(getattr(w, 'names', ()) or ())]


def _ss_cases():
    out = []
    t1 = ['T1', ['設備', 'ロット', '鋳造', '備考'], [['A', 'L1', 'C1', 'x'], ['A', ' ｌ2 ', 'c2', 'y'], ['B', 'L1', 'C1', 'dup1'], ['B', 'L1', 'C1', 'dup2'], ['B', 'L1', 'C1', 'dup3'],
                                                   ['A', None, 'C3', 'blank'], ['A', 'L4', '', 'blank2'], ['A', 1, 2.5, 'num'], ['A', '１', '2.5', 'num2'], [None, 'L9', 'C9', 'n']]]
    bb = ['b', ['k'], [['x']]]
    cc = ['C', ['k'], [['x']]]
    aa = ['A', ['k'], [['x']]]
    for wr in (None, True, 'unique'):
        for names in (['ロット'], ['ロット', '鋳造'], ['ｌｏｔ'], ['ロット', 'なし'], ['なし'], ['設備', '設備'], ['ＬＯＴ', 'ロット'], []):
            out.append(('load_index', [[t1], '', '', names, wr], lambda t, pf, tb, n, w: _ss_load(t, pf, tb, n, w)))
    names = ['ロット']
    for tabs in ([t1], [bb, t1, cc], [cc, aa, bb], [], [bb]):
        for pref in ('', 'T1', 'C', 'nothing', None):
            for tb in ('', 'T1', ' T1 ', 'zz', None, ' ', 'b'):
                out.append(('load_index', [tabs, pref, tb, ['k'] if tabs and tabs[0][0] in ('b', 'C', 'A') else names, True], lambda t, pf, tb_, n, w: _ss_load(t, pf, tb_, n, w)))
    # 正規化すると同じ名前の列が2つ（完全一致が先・なければ後の列）
    out.append(('load_index', [[['T', ['LOT', 'ｌｏｔ', 'v'], [['a', 'b', 1], ['c', 'd', 2]]]], '', '', ['LOT'], True], _ss_load))
    out.append(('load_index', [[['T', ['LOT', 'ｌｏｔ', 'v'], [['a', 'b', 1], ['c', 'd', 2]]]], '', '', ['ＬＯＴ'], True], _ss_load))
    out.append(('load_index', [[['T', ['ｌｏｔ', 'LOT', 'v'], [['a', 'b', 1], ['c', 'd', 2]]]], '', '', ['ｌｏｔ'], None], _ss_load))
    # 表の大小を無視した並び（先頭の表を読む）
    out.append(('load_index', [[['b', ['k'], [['x']]], ['C', ['k'], [['y']]]], '', '', ['k'], True], _ss_load))
    out.append(('load_index', [[['C', ['k'], [['y']]], ['b', ['k'], [['x']]]], '', '', ['k'], True], _ss_load))
    # 探す名前が全部無い（区切りの字）
    out.append(('load_index', [[t1], '', '', ['なし', 'ない'], True], _ss_load))
    # 重なりの印は1回だけ・ユニークは None
    out.append(('load_index', [[['T', ['k', 'v'], [['1', 'a'], ['1', 'b'], ['1', 'c'], ['2', 'd']]]], '', '', ['k'], True], _ss_load))
    out.append(('load_index', [[['T', ['k', 'v'], [['1', 'a'], ['1', 'b'], ['1', 'c'], ['2', 'd']]]], '', '', ['k'], 'unique'], _ss_load))
    out.append(('load_index', [[['T', ['k', 'v'], [['1', 'a'], ['1', 'b'], ['2', 'd']]]], '', '', ['k'], None], _ss_load))
    # plan_values
    dets = [{'ロット番号': 'L1', '鋳造番号': 'C1'}, {'ロット番号': '', '鋳造番号': None}, {'ｌｏｔ': 'x', 'ロット番号': 'L2'}, None, [], 'x', {'ＢＯＸ番号': ' b1 '}, {'ロット番号': 0}, {'ロット番号': 1.0, 'X': '  '}]
    prows = [None, {}, {'lotNo': 'PL', 'castingNo': 'PC', 'inspectionNo': 'PI'}, {'lotNo': '', 'castingNo': None}]
    works = [None, {}, {'ロット番号': 'WL', 'BOX番号': 'wb', 'ｂｏｘ番号': 'wz'}, {'ＢＯＸ番号': 'wbx'}]
    keys = [['ロット番号'], ['ロット番号', '鋳造番号'], ['検査番号'], ['BOX番号'], ['ボックス'], ['ロット番号', 'BOX番号', '検査番号'], ['box番号'], []]
    n = 0
    for dt in dets:
        for pr in prows:
            for wk in works:
                for ks in keys:
                    n += 1
                    if n % 3:
                        continue
                    out.append(('plan_values', [dt, pr, ks, wk], _ss_plan_values))
    # in_work / find_right
    def dfn(**kw):
        d = {'keys': [{'left': 'ロット番号', 'right': 'LOT'}, {'left': '鋳造番号', 'right': 'CAST'}], 'leftTable': 'TL', 'rightTable': 'TR', 'right': 'R1'}
        d.update(kw)
        return d
    idx_w = {'index': [[['L1', 'C1'], True], [['L2', 'C2'], True]], 'used': ['ロット番号', '鋳造番号'], 'err': None}
    idx_r = {'index': [[['L1', 'C1'], {'LOT': 'L1', 'CAST': 'C1', 'v': 1}], [['L2', 'C2'], {'LOT': 'L2', 'CAST': 'C2', '\0重なり': True, 'v': 2}], [['L3', 'C3'], None], [['L4', 'C4'], {}]],
             'used': ['LOT', 'CAST'], 'err': None}
    errs = [None, ['', None], ['読めない字', None], ['ファイルなし', 'nofile'], ['鍵', 'keys', ['ロット']], ['', 'keys']]
    details = [{'ロット番号': 'L1', '鋳造番号': 'C1'}, {'ロット番号': 'L2', '鋳造番号': 'C2'}, {'ロット番号': 'L3', '鋳造番号': 'C3'}, {'ロット番号': 'L4', '鋳造番号': 'C4'}, {'ロット番号': 'L9', '鋳造番号': 'C9'}, {'ロット番号': 'L1'}, {}]
    prs = [None, {'equipment': ' 設備A '}, {'lotNo': 'L1', 'castingNo': 'C1', 'equipment': ''}, {'equipment': None}]
    for fun, spec in (('in_work', idx_w), ('find_right', idx_r)):
        for dd in (dfn(), dfn(keys=[]), dfn(keys=[{'left': '', 'right': 'LOT'}]), dfn(right=''), dfn(right=None), dfn(multi='blank'), dfn(multi='first'), dfn(multi=''),
                   dfn(keys=[{'left': 'ロット番号', 'right': 'LOT'}, {'left': '鋳造番号', 'right': 'CAST'}, {'left': 'ロット番号', 'right': 'LOT2'}]),
                   dfn(keys=[{'left': 'ロット番号', 'right': 'LOT'}, {'left': 'ロット番号', 'right': 'LOT'}]), dfn(leftTable=None, rightTable=' x ')):
            for det in details:
                for pr in prs:
                    for e in errs[:1]:
                        for wk in (None, {'鋳造番号': 'C1'}):
                            out.append(('run_' + fun, [fun, dd, det, pr, dict(spec, err=e), wk], _ss_run))
    for fun, spec in (('in_work', idx_w), ('find_right', idx_r)):
        for e in errs:
            for used in (spec['used'], [], ['ロット番号'] if fun == 'in_work' else ['LOT']):
                out.append(('run_' + fun, [fun, dfn(), details[0], prs[1], dict(spec, err=e, used=used), None], _ss_run))
    return out


def _mi_run(scn):
    """実ファイルの上での完了突合（`actual_match.lookup`）。ファイルは一時の置き場に作り、読む先は`_source`の差し替えで渡す。
    手順（`steps`）: `write`＝ファイルを作り直す（None＝消す・字＝SQLite でない中身）／`lookup`／`forget`。"""
    import os
    import pathlib
    import sqlite3
    import tempfile
    from backend import actual_match as am
    from backend.db_access import NoEquipmentFile
    out = []
    with tempfile.TemporaryDirectory() as d:
        clock = [0]
        srcs = scn['sources']

        def path_of(key, equip):
            return pathlib.Path(d) / ('%s__%s.sqlite3' % (key, equip))

        def write(key, equip, tables):
            p = path_of(key, equip if srcs[key].get('pattern') else '')
            if p.exists():
                p.unlink()
            if tables is None:
                return
            if isinstance(tables, str):
                p.write_text(tables)
            else:
                c = sqlite3.connect(str(p))
                for name, cols_, rows in tables:
                    c.execute('CREATE TABLE [%s] (%s)' % (name, ','.join('[%s]' % x for x in cols_)))
                    for r in rows:
                        c.execute('INSERT INTO [%s] VALUES (%s)' % (name, ','.join('?' * len(cols_))), r)
                c.commit()
                c.close()
            clock[0] += 1
            t = 10 ** 18 + clock[0] * 10 ** 9
            os.utime(p, ns=(t, t))

        def source(key, equipment):
            s = srcs.get(key)
            if s is None:
                raise Exception('no source ' + key)
            if s.get('error'):
                kind, msg = s['error']
                raise (NoEquipmentFile(msg) if kind == 'nofile' else Exception(msg))
            if s.get('pattern') and equipment not in s['equips']:
                raise NoEquipmentFile('NF ' + equipment)
            return {'path': path_of(key, equipment if s.get('pattern') else ''), 'role': 'readonly', 'preferred': s.get('preferred', '')}

        saved = (am._source, am.source_pattern, am.WORK_DB_KEY)
        am._source = source
        am.source_pattern = lambda key: bool((srcs.get(key) or {}).get('pattern'))
        am.WORK_DB_KEY = scn['work']
        am.forget()
        try:
            for st in scn['steps']:
                if 'write' in st:
                    write(*st['write'])
                elif 'forget' in st:
                    am.forget()
                else:
                    out.append(am.lookup(st['lookup'][0], st['lookup'][1], scn['defs']))
        finally:
            am._source, am.source_pattern, am.WORK_DB_KEY = saved
            am.forget()
        import json
        return json.loads(json.dumps(out).replace(d, '<D>'))


def _mi_cases():
    out = []
    work = ['TW', ['ロット番号', '鋳造番号', 'BOX番号', '備考'], [['L1', 'C1', 'B1', 'w1'], ['L2', 'C2', 'B2', 'w2'], ['L2', 'C2', 'B2x', 'dup'], ['L3', '', 'B3', 'w3'], ['L4', 'C4', None, 'w4']]]
    act = ['実績', ['LOT', 'CAST', 'BOX', '開始', '終了', 'メモ'],
           [['L1', 'C1', 'B1', '2026/12/10 09:00', '2026-12-10 10:30:00', 'm1'], ['L9', 'C9', 'B9', '2026/12/10 11:00', '2026/12/10 12:00', 'm9'],
            ['L8', 'C8', 'B8', '2026-12-10 13:00', '', 'm8a'], ['L8', 'C8', 'B8', '2026-12-10 14:00', '2026-12-10 15:00', 'm8b']]]
    act2 = ['実績', ['LOT', 'CAST', 'BOX', '開始', '終了', 'メモ'], [['L1', 'C1', 'B1', '2026/12/11 09:00', '2026-12-11 10:30:00', 'new1']]]

    def srcs(**kw):
        s = {'W': {'preferred': 'TW'}, 'R': {'preferred': ''}, 'P': {'pattern': True, 'equips': ['設備A', '設備B'], 'preferred': ''}}
        s.update(kw)
        return s

    def dfn(**kw):
        d = {'name': '実績1', 'id': 1, 'left': 'W', 'right': 'R', 'leftTable': 'TW', 'rightTable': '実績',
             'keys': [{'left': 'ロット番号', 'right': 'LOT'}, {'left': '鋳造番号', 'right': 'CAST'}],
             'columns': ['メモ', 'BOX'], 'prefix': 'A_', 'startColumn': '開始', 'finishColumn': '終了', 'finishWhen': 'gone', 'take': 'some'}
        d.update(kw)
        return d

    base = [{'write': ['W', '', [work]]}, {'write': ['R', '', [act]]}, {'write': ['P', '設備A', [act]]}, {'write': ['P', '設備B', [act2]]}]
    dets = [{'ロット番号': 'L1', '鋳造番号': 'C1'}, {'ロット番号': 'L9', '鋳造番号': 'C9'}, {'ロット番号': 'L2', '鋳造番号': 'C2'}, {'ロット番号': 'L8', '鋳造番号': 'C8'},
            {'ロット番号': 'L5', '鋳造番号': 'C5'}, {'ロット番号': 'L3'}, {'ロット番号': 'L4', '鋳造番号': 'C4'}, {}, {'ロット番号': 'L1', '鋳造番号': 'C1', 'BOX番号': 'B1'}]
    prs = [{'lotNo': 'L1', 'castingNo': 'C1', 'equipment': '設備A'}, {'lotNo': 'L9', 'castingNo': 'C9', 'equipment': '設備B'}, {'lotNo': 'L2', 'equipment': '設備C'}, {}, None]
    defs_all = [
        [dfn()], [dfn(finishWhen='hit')], [dfn(finishWhen='hit'), dfn(name='実績2', id=2)], [dfn(multi='blank')], [dfn(keys=[{'left': 'ロット番号', 'right': 'LOT'}])],
        [dfn(keys=[{'left': 'ロット番号', 'right': 'LOT'}, {'left': 'BOX番号', 'right': 'BOX'}])], [dfn(right='P')], [dfn(right='P', finishWhen='hit')],
        [dfn(rightTable='なし')], [dfn(leftTable='なし')], [dfn(right='X')], [dfn(left='W', right='')], [], [dfn(keys=[])], [dfn(name=None, finishWhen='')],
        [dfn(take='all', prefix='')], [dfn(rightTable='')],
    ]
    for defs in defs_all:
        steps = list(base)
        for det in dets:
            for pr in prs:
                steps.append({'lookup': [det, pr]})
        out.append(([{'work': 'W', 'sources': srcs(), 'defs': defs, 'steps': steps}], _mi_run))
    # 仕掛の鍵が無い・読めない先
    for work_key, sources in (('', srcs()), ('X', srcs()), ('W', srcs(W={'error': ['nofile', '仕掛が無い']})), ('W', srcs(W={'error': ['other', '壊れ']})),
                              ('W', srcs(R={'error': ['nofile', '設備ファイルなし']})), ('W', srcs(R={'error': ['other', 'x']})), ('W', srcs(P={'pattern': True, 'equips': ['設備A']}))):
        steps = base + [{'lookup': [dets[0], prs[0]]}, {'lookup': [dets[1], prs[1]]}, {'lookup': [dets[4], prs[2]]}]
        for defs in ([dfn()], [dfn(finishWhen='hit')], [dfn(right='P'), dfn(right='R', name='b', id=2)]):
            out.append(([{'work': work_key, 'sources': sources, 'defs': defs, 'steps': steps}], _mi_run))
    # ファイルが無い・SQLite でない・表が無い・空
    for wr in (None, 'これはSQLiteではありません', [], [['別', ['x'], [['1']]]], [['TW', ['ロット番号'], []]]):
        for tgt in ('W', 'R'):
            steps = [{'write': ['W', '', [work]]}, {'write': ['R', '', [act]]}, {'write': [tgt, '', wr]}] + [{'lookup': [dets[i], prs[0]]} for i in (0, 1, 4)]
            for defs in ([dfn()], [dfn(finishWhen='hit')]):
                out.append(([{'work': 'W', 'sources': srcs(), 'defs': defs, 'steps': steps}], _mi_run))
    # 控え: 版が変われば読み直す・変わらなければ読み直さない・忘れる
    steps = base + [{'lookup': [dets[0], prs[0]]}, {'write': ['R', '', [act2]]}, {'lookup': [dets[0], prs[0]]}, {'write': ['R', '', [act]]}, {'lookup': [dets[0], prs[0]]},
                    {'write': ['W', '', [['TW', ['ロット番号', '鋳造番号'], [['L5', 'C5']]]]]}, {'lookup': [dets[0], prs[0]]}, {'lookup': [dets[4], prs[0]]}, {'forget': 1}, {'lookup': [dets[4], prs[0]]},
                    {'write': ['R', '', None]}, {'lookup': [dets[0], prs[0]]}, {'write': ['R', '', [act2]]}, {'lookup': [dets[0], prs[0]]}]
    for defs in ([dfn()], [dfn(finishWhen='hit')]):
        out.append(([{'work': 'W', 'sources': srcs(), 'defs': defs, 'steps': steps}], _mi_run))
    # 仕掛の表に鋳造番号が無い・ロット番号が無い（予定の値は仕掛の行から補う）
    for tw in (['TW', ['ロット番号', 'BOX番号'], [['L1', 'B1'], ['L2', 'B2']]], ['TW', ['鋳造番号', 'BOX番号'], [['C1', 'B1']]], ['TW', ['ｌｏｔ番号', 'BOX番号'], [['L1', 'B1']]]):
        steps = [{'write': ['W', '', [tw]]}, {'write': ['R', '', [act]]}] + [{'lookup': [dd, pr]} for dd in dets[:5] for pr in prs[:2]]
        for defs in ([dfn()], [dfn(keys=[{'left': 'ロット番号', 'right': 'LOT'}, {'left': 'BOX番号', 'right': 'BOX'}], finishWhen='hit')]):
            out.append(([{'work': 'W', 'sources': srcs(), 'defs': defs, 'steps': steps}], _mi_run))
    return [('lookup', a, f) for a, f in out]



def _pp_run(k, equipment, folder, pattern, files, preferred, mirrors):
    """設備ごとのファイルの選び方（`db_access.cfg_for`）。フォルダの一覧と写しの場所は差し替えで渡す。
    戻り値: ['ok', 写しのパス, 既定の表] / ['nofile', 文] / ['copying', 文]。"""
    import pathlib
    from backend import db_access as da
    saved = (da.DBS.get(k), da.pattern_files, da.mirror_local)
    da.DBS[k] = {'path': folder, 'pattern': pattern, 'role': 'readonly', 'preferred': preferred, 'label': 'L'}
    da.pattern_files = lambda key: {da.normalize_equipment_name(e): (e, pathlib.Path(p)) for e, p in files}

    def mirror_local(key, remote):
        if key not in mirrors:
            raise da.NotCopiedYet('写し待ち ' + key)
        return pathlib.Path(mirrors[key])
    da.mirror_local = mirror_local
    try:
        try:
            out = da.cfg_for(k, equipment)
            return ['ok', str(out['path']), out['preferred']]
        except da.NoEquipmentFile as e:
            return ['nofile', str(e)]
        except da.NotCopiedYet as e:
            return ['copying', str(e)]
    finally:
        if saved[0] is None:
            da.DBS.pop(k, None)
        else:
            da.DBS[k] = saved[0]
        da.pattern_files, da.mirror_local = saved[1], saved[2]


def _pp_cases():
    out = []
    files_sets = [[], [['LS4', '/f/実績_LS4.sqlite3']], [['LS4', '/f/実績_LS4.sqlite3'], ['ＬＳ５', '/f/実績_ＬＳ５.sqlite3'], ['ｍｉｘ', '/f/実績_mix.sqlite3']]]
    mirrors = [{}, {'K@LS4': '/w/ls4.sqlite3'}, {'K@LS4': '/w/ls4.sqlite3', 'K@LS5': '/w/ls5.sqlite3', 'K@MIX': '/w/mix.sqlite3'}]
    for files in files_sets:
        for mr in mirrors:
            for eq in ('LS4', 'ls4', ' LS4 ', 'ＬＳ４', 'LS5', 'ls５', 'MIX', 'mix', 'なし', ''):
                for pat in ('実績_{設備}.sqlite3', '{設備}.db'):
                    out.append(('pick', ['K', eq, '/f', pat, files, '実績', mr], _pp_run))
    out.append(('pick', ['K', 'LS4', '/f', '実績_{設備}.sqlite3', files_sets[1], '', mirrors[1]], _pp_run))
    return out



def _le_run(fun, args, rows):
    """ロットの設計設備の判定（`lot_equipment`）。仕掛の行は筋書き（`rows`）で差し替える。
    `work`＝予定の行の`lotNo`で引く／`lot`＝ロット番号だけで引く（どちらも字にしたロット番号が鍵）。"""
    import copy
    from backend import actual_match as am
    from backend import lot_equipment as le
    saved = (am.work_row, am.lot_row)
    am.work_row = lambda detail, plan: copy.deepcopy(rows['work'].get(str((plan or {}).get('lotNo'))))
    am.lot_row = lambda lot: copy.deepcopy(rows['lot'].get(str(lot)))
    try:
        a = copy.deepcopy(args)
        if fun == 'plan_warning':
            w = le.plan_warning(a[0], a[1])
            return [w, a[1]]
        r = getattr(le, fun)(*a)
        return list(r) if isinstance(r, tuple) else r
    finally:
        am.work_row, am.lot_row = saved


def _le_cases():
    rows = {'work': {'L1': {'BOX設計_設備名': 'LS4'}, 'L2': {'設備': ' ＬＳ５ '}, 'L3': {}, 'L4': None, 'L6': {'BOX設計_設備名': '  ', '設備': 'ＬＳ4・LS5'}, 'L7': {'設備': 12}},
            'lot': {'L3': {'設備': 'LS4'}, 'L4': {'BOX設計_設備名': '', '設備': 'X'}, 'L5': {'設備': 'LS5'}, 'L8': {'設備': 'ls4'}, '0': {'設備': 'ZERO'}}}
    out = []
    for v in ('LS4', ' ｌｓ ４ ', 'Ｌ　Ｓ', '', None, 12, 'a\tb c', 'ﾗｲﾝ'):
        out.append(('norm', [v], _le_run_norm))
    for e in ('LS4', 'ls4', ' ＬＳ ４ ', 'LS', '', None, 'X'):
        for d in ('LS4', 'ＬＳ４/LS5', 'LS', '', None, 'LS44'):
            out.append(('matches', [e, d], _le_run_matches))
    lots = ['L1', 'L2', 'L3', 'L4', 'L5', 'L6', 'L7', 'L9', None, '', 0, ' L1 ']
    dets = [None, {}, {'equipment': 'LS4'}, {'設備': ' ＬＳ５ '}, {'BOX設計_設備名': 'LS4', 'equipment': 'LS5'}, {'ロット番号': 'L8'}, {'ロット番号': 'L5', 'lotNo': 'LD'}, {'equipment': '  '}]
    for lot in lots:
        for det in dets:
            for cast in ('', 'C1', None):
                out.append(('design_of', [lot, det, cast], _le_run_plain('design_of', rows)))
                for eq in ('LS4', 'LS5', '', None):
                    out.append(('mismatch', [eq, lot, det, cast], _le_run_plain('mismatch', rows)))
                    out.append(('issue', [eq, lot, det, cast], _le_run_plain('issue', rows)))
    for kind in ('作業', ' 作業 ', '設備停止', '', None):
        for children in (None, [], [{'lotNo': 'L1', 'detail': {}}, {'lotNo': 'L9', 'castingNo': 'C'}], [{'lotNo': 'L2'}]):
            for lot in ('L1', 'L5', 'L9'):
                out.append(('add_issue', ['LS5', kind, lot, {}, '', children], _le_run_plain('add_issue', rows)))
    ents = [{'kind': '作業', 'state': '予定', 'lotNo': 'L%d' % i, 'detail': {}, 'castingNo': ''} for i in (1, 2, 3, 4, 5, 6, 7, 9)]
    for eq in ('LS4', 'LS5', ''):
        for sub in (ents[:1], ents[:2], ents, ents * 2, [], [dict(e, state='完了') for e in ents], [dict(e, state='取消') for e in ents[:3]],
                    [dict(ents[0], kind='設備停止')], [dict(ents[0], lotNo=None), dict(ents[1], lotNo='')], [{'kind': '作業', 'state': '作業中', 'lotNo': 'L1'}]):
            out.append(('plan_warning', [eq, sub], _le_run_plain('plan_warning', rows)))
    return out


def _le_run_plain(fun, rows):
    return lambda *args: _le_run(fun, list(args), rows)


def _le_run_norm(v):
    from backend import lot_equipment as le
    return le.norm(v)


def _le_run_matches(e, d):
    from backend import lot_equipment as le
    return le.matches(e, d)



def _prs_run_payload(*args):
    """予定の応答の組み立て（`plan_response.payload`）。Python の例外は`'Err'`へ（呼び手が写す）。"""
    import copy
    from backend import plan_response as pr
    try:
        return pr.payload(*copy.deepcopy(list(args)))
    except (KeyError, TypeError, AttributeError):
        return 'Err'


def _prs_cases():
    from backend import plan_response as pr
    out = []
    for raw in (None, '', '0', '8', '12.5', ' 3 ', '-5', '-0', '2160', '2161', '99999', 'inf', '-inf', 'nan', 'NaN', 'abc', '1e3', '1_0', '1__0', '＋７', '１２', '0x10', '.5', '5.', '+4', '--1', '1e400', '2159.5', '2160.0', '2159.999', '0.0001'):
        out.append(('history_hours_arg', [raw], pr.history_hours_arg))
    for raw in (None, '', 'auto', 'confirm', ' CONFIRM ', 'Auto', 'x', 0, 1, 'ｃｏｎｆｉｒｍ', [], {}, False):
        out.append(('sync_mode_of', [raw], pr.sync_mode_of))
    from backend import lot_identity as li
    for raw in ('', '{}', '{"keys":["A","B"],"pass":["C","A"]}', '{"keys":[],"pass":["X"]}', {'keys': ['ロット番号', '回'], 'pass': ['Z']}, None, 5):
        out.append(('conf_json', [raw], li.parse))
    ent = lambda **k: dict({'kind': '作業', 'lotNo': 'L1'}, **k)
    results = [
        {'entries': [], 'anchor': None},
        {'entries': [ent()], 'anchor': '2026-12-10 09:00', 'anchorRounded': '2026-12-10 09:05', 'loadFactor': {'a': 1}, 'historyHours': 24.0, 'historyKey': 'h24', 'historyFrom': '2026-12-09 09:00', 'runMode': 'strict', 'strictTop': {'lotNo': 'L1'}, 'warnings': ['W1', '', None], 'timings': {'expand': 3.5, 'total': 99}},
        {'entries': [ent(actualSource={'完了': 'x', '開始': 'y'}), ent(actualSource={'新列': 1, '完了': 2}), ent(actualSource=None), ent(actualSource={}), ent()]},
        {'entries': [ent()], 'warnings': None, 'timings': None},
        {'entries': [ent(), ent()], 'warnings': ['A', 'B'], 'historyHours': None},
        {'entries': None},
        {'warnings': ['x']},
        [],
    ]
    confs = [{'keys': ['ロット番号'], 'pass': [], 'note': '', 'isDefault': True}, {'keys': ['A', 'B'], 'pass': ['C'], 'note': 'メモ', 'isDefault': False}]
    for ri, res in enumerate(results):
        for history in (None, 'h8', ''):
            for stale, note, lotw in ((False, None, ''), (True, '残した', 'LS5の設備違い'), (False, '', 'W'), (True, '', None), (False, 0, '')):
                for times_ok, sync in ((True, 'confirm'), (False, 'zzz'), (False, None)):
                    args = ['LS4', res, history, 8.0 if history is None else 72.0, (7 if ri % 2 else None), stale, note, lotw,
                            ['完了時刻', '開始'] if ri % 3 else [], confs[ri % 2], sync, times_ok, {'snapshot': 1.5, 'x': 2}, 12.34 + ri]
                    out.append(('payload', args, _prs_run_payload))
    for total in (0.0, 0.05, 0.15, 0.25, 0.35, 1234.5678, 2.675, 1e-9, 0.04999):
        out.append(('payload', ['LS4', {'entries': [ent()]}, None, 8.0, None, False, None, '', [], confs[0], 'auto', True, {}, total], _prs_run_payload))
    return out


def _lo_cases():
    from backend.repositories import master_repo as mr
    out = []
    stored = (None, '', ' ', '*', ' * ', 'LS4', 'ls4', ' ＬＳ４ ', 'LS4,LS5', 'LS4、LS5', 'LS4, ,LS5', ',,', 'LS5,*', '*,LS5', 'Ａ、ｂ,C', 12, 0, [], '、', 'LS4\u3000')
    equips = ('LS4', 'ls4', 'ＬＳ５', ' LS5 ', '', None, 'X', 12, '*')
    for st in stored:
        out.append(('field_reorder_equipment_list', [st], mr.field_reorder_equipment_list))
        for eq in equips:
            out.append(('field_reorder_equipment_allows', [st, eq], mr.field_reorder_equipment_allows))
    for mode in ('edit', 'view', 'schedule', '', None, 'x'):
        for cs in (True, False, None, 0, 1):
            for cf in (True, False, None):
                for st in ('', '*', 'LS4', 'LS5、LS4', None):
                    for eq in ('LS4', 'LS5', '', None):
                        out.append(('line_ops_decide', [mode, {'canSchedule': cs, 'canFieldReorder': cf, 'fieldReorderEquipment': st}, eq], mr.line_ops_decide))
    out.append(('line_ops_decide', ['edit', {}, 'LS4'], mr.line_ops_decide))
    out.append(('line_ops_decide', ['edit', {'canFieldReorder': True}, 'LS4'], mr.line_ops_decide))
    return out


def _as_run(fun):
    """アクセスモードの答え方（`access_state`）。Python の KeyError は`'Err'`へ。"""
    def run(*args):
        import copy
        from backend import access_state as st
        try:
            r = getattr(st, fun)(*copy.deepcopy(list(args)))
        except (KeyError, TypeError):
            return 'Err'
        return list(r) if isinstance(r, tuple) else r
    return run


def _as_cases():
    out = []
    fl = lambda e, s, **k: dict({'canEdit': e, 'canSchedule': s, 'canFieldReorder': False, 'fieldReorderEquipment': ''}, **k)
    flag_sets = [fl(True, True), fl(True, False), fl(False, True), fl(False, False), fl(1, 0), fl(None, ''), fl([], {'a': 1}), {}, {'canEdit': True}, {'canEdit': False}]
    for raw in ('edit', 'view', 'schedule', ' edit ', 'EDIT', 'x', '', None, 0, 1, False, [], 'ｅｄｉｔ', 'edit\n', 5):
        for f in flag_sets:
            out.append(('set_decide', [raw, f], _as_run('set_decide')))
    for f in flag_sets:
        out.append(('initial_mode', [f], _as_run('initial_mode')))
    revs = (None, {'by': 'A', 'byPc': 'P', 'reason': 'r', 'remainingSec': 60})
    for role in ('', '開発者', 'メンテナンス者', '一般ユーザー', '設備作業者', 'x', None):
        for stored in ('', '非表示', '閲覧のみ', '部分的編集可', '編集可', 'x', None):
            for col in ('', '変更不可', '自分の分だけ', '編集可', 'x', None):
                f = fl(True, False, role=role, masterEditStored=stored, columnEdit=col)
                out.append(('payload', ['edit', f, 'u1', 'PC1', 'env', revs[0]], _as_run('payload')))
    for f in flag_sets + [fl(True, True, error='ValueError: x'), fl(False, True, role='開発者', masterEditStored='閲覧のみ', columnEdit='自分の分だけ')]:
        for mode in ('edit', 'view', 'schedule', 'x'):
            out.append(('payload', [mode, f, 'ログイン', None, '', revs[1]], _as_run('payload')))
    return out


_AR_FULL = ('CREATE TABLE [アクセス権限マスタ] ([権限ID] INTEGER PRIMARY KEY AUTOINCREMENT, [ログインID] TEXT, [PC名] TEXT, [編集可否] INTEGER, [表示順] INTEGER, [有効] INTEGER, '
            '[更新日時] DATETIME, [更新者ID] TEXT, [スケジュール可否] INTEGER, [現場段取り可否] INTEGER, [現場段取り対象設備] TEXT, [権限区分] TEXT, [マスタ編集] TEXT, [表示列編集] TEXT)')
_AR_NOROLE = ('CREATE TABLE [アクセス権限マスタ] ([権限ID] INTEGER PRIMARY KEY AUTOINCREMENT, [ログインID] TEXT, [PC名] TEXT, [編集可否] INTEGER, [表示順] INTEGER, [有効] INTEGER, '
              '[更新日時] DATETIME, [更新者ID] TEXT, [スケジュール可否] INTEGER, [現場段取り可否] INTEGER, [現場段取り対象設備] TEXT)')
_AR_OLD = ('CREATE TABLE [アクセス権限マスタ] ([権限ID] INTEGER PRIMARY KEY AUTOINCREMENT, [ログインID] TEXT, [PC名] TEXT, [編集可否] INTEGER, [表示順] INTEGER, [有効] INTEGER, '
           '[更新日時] DATETIME, [更新者ID] TEXT)')
_AR_COLS = ['ログインID', 'PC名', '編集可否', '表示順', '有効', '更新日時', '更新者ID', 'スケジュール可否', '現場段取り可否', '現場段取り対象設備', '権限区分', 'マスタ編集', '表示列編集']


def _ar_run(fun, ddl, cols, rows, login, pc):
    """権限の行を読む（`master_repo`）。本番と同じ読み取り専用の接続（列を足せない）で読む。"""
    import sqlite3
    from backend.repositories import master_repo as mr
    c = sqlite3.connect(':memory:')
    if ddl:
        c.execute(ddl)
        for r in rows:
            c.execute('INSERT INTO [アクセス権限マスタ] (%s) VALUES (%s)' % (','.join('[%s]' % x for x in cols), ','.join('?' * len(cols))), r)
        c.commit()
    c.execute('PRAGMA query_only=ON')
    if fun == 'permission_rows':
        return [list(r) for r in mr.access_permission_master_rows(c)]
    return mr.permission_flags(c, login, pc)


def _ar_cases():
    out = []
    ids = [('', ''), ('A', ''), ('', 'P1'), ('A', 'P1'), ('a', 'p1'), (' Ａ ', 'Ｐ１'), ('B', 'P1'), ('A', 'P2'), (None, None), ('Z', 'Z')]
    rows = [['A', 'P1', 1, 1, 1, '2026-12-01', 'u', 1, 1, 'LS4、LS5', '開発者', '編集可', '変更不可'],
            ['A', '', 0, 2, 1, '2026-12-02', 'u', 0, 1, '*', 'メンテナンス者', '閲覧のみ', '自分の分だけ'],
            ['', 'P1', 1, 3, 1, None, None, 1, 0, '', '設備作業者', '', ''],
            ['', '', 1, 4, 1, None, None, 0, 0, None, None, None, None],
            ['B', 'P1', 1, 5, 0, None, None, 1, 1, 'x', '開発者', '編集可', '編集可'],
            ['C', 'P9', 1, 5, '0', None, None, 1, 1, 'x', '開発者', '編集可', '編集可'],
            ['D', 'P9', 1, 6, '', None, None, 1, 1, 'x', '開発者', '編集可', '編集可'],
            [' ａ ', 'p2', 0, 0, None, None, None, 1, 0, ' 設備A ', '一般ユーザー', 'x', 'x'],
            ['E', '', 1.0, 7, 1.0, None, None, 1, 1, 'LS4', '一般ユーザー', '部分的編集可', '自分の分だけ']]
    for ddl, cc in ((_AR_FULL, _AR_COLS), (_AR_NOROLE, _AR_COLS[:10]), (_AR_OLD, _AR_COLS[:7])):
        rr = [r[:len(cc)] for r in rows]
        out.append(('permission_rows', [ddl, cc, rr, None, None], _ar_run_rows))
        for lg, pc in ids:
            out.append(('permission_flags', [ddl, cc, rr, lg, pc], _ar_run_flags))
        for k in range(len(rr)):
            for lg, pc in ids[:5]:
                out.append(('permission_flags', [ddl, cc, rr[k:k + 1], lg, pc], _ar_run_flags))
    out.append(('permission_rows', [_AR_FULL, _AR_COLS, [], None, None], _ar_run_rows))
    out.append(('permission_flags', [_AR_FULL, _AR_COLS, [], 'A', 'P1'], _ar_run_flags))
    out.append(('permission_rows', ['', [], [], None, None], _ar_run_rows))
    out.append(('permission_flags', ['', [], [], 'A', 'P1'], _ar_run_flags))
    return out


def _ar_run_rows(ddl, cols, rows, login, pc):
    return _ar_run('permission_rows', ddl, cols, rows, login, pc)


def _ar_run_flags(ddl, cols, rows, login, pc):
    return _ar_run('permission_flags', ddl, cols, rows, login, pc)


def _mg_run(method, bp, ep, mode, revoked, role, level):
    """Python の書込ガード（`write_decision` ＋ `_master_edit_error` と同じ材料の渡し方）の答え。マスタの Blueprint 以外では権限を読まない。"""
    def reason():
        if bp not in master_repo.MASTER_WRITE_BLUEPRINTS:
            return None
        ok, why = master_repo.master_write_check(role, level, bp, ep)
        return None if ok else why
    return list(access_mode.write_decision(method, ep, bp, lambda: mode, lambda: revoked, lambda: False, reason, lambda: False))


def _mg_cases():
    mr = master_repo
    eps = ([e for e in list(mr.MASTER_EDIT_EXEMPT_ENDPOINTS)[:6] + list(mr.MASTER_EDIT_INLINE_ENDPOINTS) + list(mr._ADMIN_WRITE_ENDPOINTS)[:3]]
           + ['masters.choice_link_register', 'masters.equipment_master_register', 'schedule.plan_add', 'schedule.plan_reorder', 'measurement.save'])
    rev = {'by': '管理者', 'byPc': 'P9', 'reason': '試験', 'remainingSec': 130}
    out = []
    for ep in eps:
        bp = ep.split('.')[0]
        for mode in ('edit', 'view', 'schedule'):
            for rv in (None, rev):
                for role, level in (('開発者', '編集可'), ('一般ユーザー', '閲覧のみ'), ('メンテナンス者', '部分的編集可'), ('設備作業者', '非表示')):
                    out.append(('check', ['POST', bp, ep, mode, rv, role, level], _mg_run))
    out += [('check', ['GET', 'masters', 'masters.choice_link_list', 'view', rev, '一般ユーザー', '非表示'], _mg_run)]
    for bp in ('path_config', 'master_tables', 'cleanup', 'rne'):
        for level in ('編集可', '部分的編集可', '閲覧のみ'):
            out.append(('check', ['POST', bp, bp + '.x', 'edit', None, '開発者', level], _mg_run))
    return out


# ---- table_def（マスタ1表の列定義・§9.742）。筋書きを順に実行し、各手の答えを並べる ----------------
_TD_SPEC = {'table': '試験マスタ', 'key': '試験ID', 'columns': [['名前', 'TEXT'], ['順', 'INTEGER']], 'order_by': '[順],[試験ID]'}
_TD_OLD = ['CREATE TABLE [試験マスタ] ([試験ID] INTEGER PRIMARY KEY AUTOINCREMENT, [名前] TEXT)', "INSERT INTO [試験マスタ] ([名前]) VALUES ('x')"]


def _td_norm(v):
    """日時は「入っていること」だけ見る（時計は合わせられない）。"""
    if isinstance(v, dict):
        return {k: ('T' if k in ('登録日時', '更新日時') and isinstance(x, str) and len(x) >= 19 else _td_norm(x)) for k, x in v.items()}
    if isinstance(v, list):
        return [_td_norm(x) for x in v]
    return v


def _td_run(spec, pre, steps):
    import sqlite3
    from backend.repositories.table_def import TableDef
    c = sqlite3.connect(':memory:')
    c.create_function('Now', 0, lambda: datetime.datetime.now().isoformat(sep=' '))
    for q in pre:
        c.execute(q)
    t = TableDef(spec['table'], spec['key'], [tuple(x) for x in spec['columns']], spec.get('order_by', ''))
    out = []
    for st in steps:
        op = st['op']
        try:
            if op == 'ensure':
                if t.exists(c):
                    r = t.add_missing(c)
                else:
                    t.create(c)
                    r = None
            elif op == 'exists':
                r = t.exists(c)
            elif op == 'create_sql':
                r = t.create_sql()
            elif op == 'add_missing':
                r = t.add_missing(c)
            elif op == 'insert':
                r = t.insert(c, st['vals'], st['uid'])
            elif op == 'update':
                r = t.update(c, st['key'], st['vals'], st['uid'])
            elif op == 'delete':
                r = c.cursor().execute(f'DELETE FROM [{t.table}] WHERE [{t.key}]=?', [st['key']]).rowcount
            elif op == 'get':
                r = t.get(c, st['key'])
            else:
                r = t.fetch(c, st.get('where', ''), st.get('args', []), st.get('order'))
        except ValueError:
            r = {'error': 'value'}
        except sqlite3.Error:
            r = {'error': 'db'}
        out.append(_td_norm(r))
    return out


def _td_cases():
    ins = lambda v, u='u1': {'op': 'insert', 'vals': v, 'uid': u}
    base = [{'op': 'exists'}, {'op': 'create_sql'}, {'op': 'ensure'}, {'op': 'exists'}, {'op': 'ensure'}]
    out = []
    for steps in (
        base + [ins({'名前': 'b', '順': 2}), ins({'名前': 'a', '順': 1}), {'op': 'fetch'}, {'op': 'get', 'key': 1}, {'op': 'get', 'key': 99}],
        base + [ins({'名前': 'b', '順': 2}), {'op': 'update', 'key': 1, 'vals': {'名前': 'B'}, 'uid': 'u2'}, {'op': 'fetch'},
                {'op': 'update', 'key': 7, 'vals': {'名前': 'z'}, 'uid': 'u2'}],
        base + [ins({'綴り違い': 1}), {'op': 'update', 'key': 1, 'vals': {'綴り違い': 1}, 'uid': 'u'}, {'op': 'fetch'}],
        base + [ins({'名前': 'a', '順': 3}), ins({'名前': 'b', '順': 1}), ins({'名前': 'c', '順': 2}),
                {'op': 'fetch', 'where': '[順]>=?', 'args': [2]}, {'op': 'fetch', 'where': '[名前]=?', 'args': ['b']},
                {'op': 'fetch', 'order': '[名前] DESC'}, {'op': 'fetch', 'order': ''}, {'op': 'delete', 'key': 2}, {'op': 'fetch'}],
        base + [ins({'名前': None, '順': None}), ins({'名前': 1.5, '順': 'x'}), ins({'名前': '日本語[括弧]', '順': 0}), {'op': 'fetch'}],
    ):
        out.append(('scenario', [_TD_SPEC, [], steps], _td_run))
    # 古い表（業務の列・監査列が足りない）: 足す前でも読める・足す・2回目は何も足さない
    old = [{'op': 'fetch'}, {'op': 'get', 'key': 1}, {'op': 'add_missing'}, {'op': 'add_missing'}, {'op': 'fetch'},
           ins({'名前': 'n', '順': 5}), {'op': 'fetch'}]
    out.append(('scenario', [_TD_SPEC, _TD_OLD, old], _td_run))
    out.append(('scenario', [_TD_SPEC, _TD_OLD, [{'op': 'ensure'}, {'op': 'fetch'}]], _td_run))
    out.append(('scenario', [{**_TD_SPEC, 'order_by': ''}, _TD_OLD, [{'op': 'fetch'}]], _td_run))
    out.append(('scenario', [{**_TD_SPEC, 'order_by': '[名前] DESC,[順]'}, _TD_OLD, [{'op': 'fetch'}]], _td_run))
    return out


def _id_run(steps):
    """端末の名乗り（`access_mode`）の筋書き。出どころは筋書きの値で差し替え、覚えている名前は最初に空へ戻す。"""
    from backend import access_mode as am
    saved = (am._pc_name_override, am._pc_name_candidates, am._relayed_identity, am._login_candidates)
    am._pc_name_cache.update({'name': '', 'source': '', 'tried': []})
    out = []
    try:
        for st in steps:
            op = st['op']
            am._pc_name_override = lambda st=st: am._usable_pc_name(st.get('override'))
            am._pc_name_candidates = lambda st=st: [tuple(x) for x in st.get('cands', [])]
            rel = st.get('relayed')
            am._relayed_identity = lambda rel=rel: tuple(rel) if rel is not None else None
            am._login_candidates = lambda st=st: iter(st.get('logins', []))
            if op == 'resolve':
                out.append(am.resolve_pc_name(bool(st.get('force'))))
            elif op == 'info':
                out.append(am.pc_name_info())
            elif op == 'pc':
                out.append(am.current_pc_name())
            else:
                out.append(am.current_login_id())
    finally:
        am._pc_name_override, am._pc_name_candidates, am._relayed_identity, am._login_candidates = saved
    return out


def _rp_run(spec):
    """`records_plan` の3段（置き場の全部→読み方の計画→合わせた行）を1つの場面で通す。"""
    copies = spec.get('copies') or {}
    tables = spec.get('tables') or {}
    paths = records_plan.paths_all(spec.get('files') or [], spec.get('meas'), spec.get('export'))
    plan = records_plan.read_plan(paths, [tuple(t) for t in spec.get('targets') or []], set(spec.get('mine') or []), lambda k, r: copies.get(k))
    rows = records_plan.merged(plan, spec.get('share'), lambda u: tables.get(u) or [])
    return {'paths': paths, 'plan': [list(x) for x in plan], 'rows': rows}


def _rp_cases():
    def r(i, at, **kw):
        return dict({'id': i, 'updated_at': at}, **kw)
    out = []
    base = {'share': '/s', 'files': ['/s/a/r.sqlite3', '/s/b/r.sqlite3'], 'meas': '/m/r.sqlite3', 'export': '/e/r.sqlite3',
            'targets': [['records:a', '/s/a/r.sqlite3'], ['records:b', '/s/b/r.sqlite3'], ['records:_export', '/e/r.sqlite3']],
            'copies': {'records:a': '/w/a.sqlite3', 'records:b': None, 'records:_export': '/w/e.sqlite3'},
            'tables': {'/w/a.sqlite3': [r('1', '2024-01-01T00:00:00'), r('2', '2024-01-02T00:00:00')],
                       '/m/r.sqlite3': [r('1', '2024-01-03T00:00:00'), r('3', '2024-01-01T00:00:00'), r('', 'x'), {'updated_at': 'y'}],
                       '/w/e.sqlite3': [r('2', '2024-01-02T00:00:00'), r('4', None)]}}
    out.append(('scenario', [base], _rp_run))
    out.append(('scenario', [dict(base, share=None)], _rp_run))
    out.append(('scenario', [dict(base, mine=['/s/a/r.sqlite3'], tables=dict(base['tables'], **{'/s/a/r.sqlite3': [r('9', '2024-02-01T00:00:00')]}))], _rp_run))
    out.append(('scenario', [dict(base, files=['/s/a/r.sqlite3', '/s/a/r.sqlite3'], meas=None, export=None)], _rp_run))
    out.append(('scenario', [dict(base, files=[], targets=[], copies={})], _rp_run))
    out.append(('scenario', [dict(base, meas='/s/a/r.sqlite3')], _rp_run))
    out.append(('scenario', [dict(base, copies={'records:a': '/m/r.sqlite3', 'records:b': '/m/r.sqlite3', 'records:_export': None})], _rp_run))
    out.append(('scenario', [dict(base, targets=[['', '/s/a/r.sqlite3'], ['k', '/s/b/r.sqlite3'], ['k2', '/s/b/r.sqlite3']], copies={'k': '/w/a.sqlite3', 'k2': '/w/a.sqlite3'})], _rp_run))
    # 同じ写しを2つの実物が指す: 先に読んだ置き場（共有の外）の印のまま
    dup = {'share': '/s', 'files': ['/x/a/r.sqlite3', '/s/b/r.sqlite3'], 'meas': None, 'export': None,
           'targets': [['k1', '/x/a/r.sqlite3'], ['k2', '/s/b/r.sqlite3']], 'copies': {'k1': '/w/c', 'k2': '/w/c'},
           'tables': {'/w/c': [r('1', 't1')]}}
    out.append(('scenario', [dup], _rp_run))
    # 同じ日時: 共有側の印を立てる／古い版は残さない／日時が空の行
    same = {'share': '/s', 'files': ['/s/a/r.sqlite3'], 'meas': '/m/r.sqlite3', 'export': None, 'targets': [], 'copies': {},
            'tables': {'/s/a/r.sqlite3': [r('1', 't1'), r('2', 't2'), r('5', None)], '/m/r.sqlite3': [r('1', 't1'), r('2', 't9'), r('5', None), r('6', '')]}}
    out.append(('scenario', [same], _rp_run))
    out.append(('scenario', [dict(same, files=['/m/r.sqlite3'], meas='/s/a/r.sqlite3')], _rp_run))
    out.append(('scenario', [dict(same, share='/')], _rp_run))
    out.append(('scenario', [dict(same, share='/s/a')], _rp_run))
    return out


def _id_cases():
    c_ok = [['設定（共通設定のPC名）', ''], ['socket.gethostname()', 'PC-A'], ['COMPUTERNAME', 'PCA']]
    c_none = [['socket.gethostname()', 'localhost'], ['COMPUTERNAME', ''], ['HOSTNAME', None]]
    c_second = [['socket.gethostname()', 'localhost'], ['COMPUTERNAME', 'Win-1.'], ['HOSTNAME', 'h']]
    c_long = [['socket.gethostname()', 'x' * 90]]
    out = []
    for cands in (c_ok, c_none, c_second, c_long, []):
        for ov in ('', 'MINE', ' mine ', 'localhost', None):
            for relayed in (None, ['rl', 'rp'], ['rl', ''], ['', 'rp'], ['', '']):
                steps = [{'op': 'info', 'cands': cands, 'override': ov, 'relayed': relayed},
                         {'op': 'pc', 'cands': cands, 'override': ov, 'relayed': relayed},
                         {'op': 'info', 'cands': c_second, 'override': ov, 'relayed': relayed},
                         {'op': 'resolve', 'cands': c_ok, 'override': '', 'force': True},
                         {'op': 'resolve', 'cands': c_second, 'override': '', 'force': False},
                         {'op': 'info', 'cands': c_second, 'override': 'NEW', 'relayed': None},
                         {'op': 'info', 'cands': c_second, 'override': '', 'relayed': None}]
                out.append(('scenario', [steps], _id_run))
    for logins in ([], [None, ''], [' a '], [None, ' b ', 'c'], ['', ' '], [12, 'x'], ['\u3000z\u3000']):
        for relayed in (None, ['rl', 'rp'], ['', 'rp'], ['rl', ''], ['', '']):
            out.append(('scenario', [[{'op': 'login', 'logins': logins, 'relayed': relayed}]], _id_run))
    return out


def _sn_cases():
    """共有の予定の写しを取り直すかの決め（`schedule_snapshot`）。"""
    import itertools
    from backend import schedule_snapshot as sn
    out = []
    sigs_now = (None, [1, 2], [9, 9])
    for en, ver, beh, sn_now, sk, now, ce in itertools.product((True, False), (None, 0, 100.5), (True, False), sigs_now, (None, [1, 2]), (105.0, 130.5, 131.0, 200.0), (True, False)):
        out.append(('snapshot_fresh', [en, ver, beh, sn_now, sk, now, 30.0, ce], sn.snapshot_fresh))
    for en, cf, pa, beh, rev, sig, known, mine in itertools.product((True, False), (True, False), (True, False), (True, False), (None, 5), (None, [1, 2], [3, 3]), (None, [1, 2]), (None, 5, 4)):
        out.append(('check_plan', [en, cf, pa, beh, rev, sig, known, mine], sn.check_plan))
    return out


def _fc_cases():
    from backend import query_join as qj
    out = []
    times = [None, '', ' ', '2026-12-10', '2026-12-10 09:00', '2026-12-10 09:00:00', '2026-12-10T09:00:00', '2026-12-10T09:00:00.5', '2026-12-10 09:00:00.123456', '2026-12-10 09',
             '20261210', '20261210T090000', '20261210 0900', '2026/12/10', '2026/12/10 09:00', '2026/12/10 09:00:00', '2026/1/5', '2026/1/5 9:5', '2026/1/5 9:5:3',
             '2026-1-5', '2026-1-5 9:5', '2026-1-5 9:5:3', '20261210090000', '2026121009', '２０２６／１２／１０', '２０２６-１２-１０　０９：００', '  2026-12-10 09:00  ',
             '2026-02-30', '2026/02/30', '2026-13-01', '2026-12-10 24:00', '2026-12-10 09:60', '2026/12/10 09:00:60', '2026/12/10 09:00:61', '0000-01-01', '0000/01/01',
             'abc', '2026', '2026-12', 'T09:00', '2026-12-10T', '2026-12-10x09:00', '2026-12-10é09:00', '2026-12-10 09.5', '2026-12-10 0900.5', '2026-12-10 090000.5', '2026-12-10 09,5', '2026-12-10 09:00:00,5', '2026-12-10T09:00:00.', '2026-12-10 9:00', '2026-12-10 09:0', '2026-12-10 09:00:', '2026-12-10T09:00:00.123456789', 20261210, 20261210090000, 1.5, 20261210.0, True, False, 0,
             '2026-12-10 09:00:00.5', '2026-12-10 09:00.5', '2026-12-10 0900', '2026/12/10  09:00', '2026/12/10\t09:00', '2026/12/10 9', '2026/12/32', '2026/12/ 5', '2026/ 1/5',
             '2026-12-10 09:00:00 ', '2026-12-10  09:00:00', '9999-12-31 23:59:59', '1900-01-01', '2026/1/1 24:00', '2026/12/10 09:00:00.5', '2026-12-10T09:00:00.1234567']
    for v in times:
        out.append(('parse_finish_time', [v], qj.parse_finish_time))
    for raw in (None, '', 'times', 'some', 'all', ' some ', 'ALL', 'x', 0, 1, []):
        for cols in (None, [], ['A'], ['', ''], 'x'):
            out.append(('take_of', [raw, cols], lambda r, c: __import__('backend.repositories.master_repo', fromlist=['x']).take_of(r, c)))
    row = {'ロット': 'L1', '開始': '2026/12/10 09:00', '終了': '2026-12-10 10:30:00', 'ｂｏｘ': 'b', 'BOX': 'B', '備考': 'x', '\0設備': 'E', 'ＡＢＣ': 1, 'a': None}
    ds = []
    for take in (None, 'times', 'some', 'all', ' ALL ', 'zz'):
        for cols in (None, [], ['備考'], ['ＢＯＸ', 'abc'], ['なし']):
            for sc, fc in (('開始', '終了'), ('', ''), (None, '終了'), ('ｋａｉｓｈｉ', '終了 '), ('開始', '終了不明'), (' ', None)):
                for pref in (None, '', 'P_'):
                    d = {}
                    if take is not None:
                        d['take'] = take
                    if cols is not None:
                        d['columns'] = cols
                    if sc is not None:
                        d['startColumn'] = sc
                    if fc is not None:
                        d['finishColumn'] = fc
                    if pref is not None:
                        d['prefix'] = pref
                    ds.append(d)
    for i, d in enumerate(ds):
        out.append(('take_columns', [d, row], qj.take_columns))
        out.append(('start_time_of', [d, row], qj.start_time_of))
        out.append(('finish_time_of', [d, row], qj.finish_time_of))
    row2 = dict(row, **{'': 'z'})
    for d in ({'take': 'times'}, {'take': 'times', 'startColumn': None, 'finishColumn': ''}, {'take': 'some', 'columns': ['備考'], 'startColumn': ' '}, {'startColumn': None}):
        out.append(('take_columns', [d, row2], qj.take_columns))
    fdefs = [[], [{}], [{'take': 'all'}], [{'take': 'times', 'startColumn': '開始', 'finishColumn': '終了'}],
             [{'take': 'some', 'columns': ['備考', '開始'], 'startColumn': '開始', 'finishColumn': '終了', 'prefix': 'P_'}],
             [{'take': 'some', 'columns': ['備考'], 'startColumn': ' ', 'finishColumn': None}, {'columns': ['備考', 'x'], 'startColumn': '開始'}],
             [{'take': 'some', 'columns': ['a', 'a'], 'prefix': 'q'}, {'take': 'some', 'columns': ['qa'], 'prefix': ''}],
             [{'take': 'all', 'columns': []}, {'columns': ['z'], 'startColumn': 'z', 'finishColumn': 'z'}],
             [{'startColumn': '開始', 'finishColumn': '終了'}, {'startColumn': '開始', 'finishColumn': '終了', 'prefix': 'B_'}]]
    for dd in fdefs:
        out.append(('finish_column_names', [dd], lambda ds: qj.finish_column_names(ds)))
    out.append(('start_time_of', [{'startColumn': 'k'}, {'k': '', 'ｋ': '2026-12-10'}], qj.start_time_of))
    out.append(('start_time_of', [{'startColumn': 'k'}, {'k': None, 'ｋ': '2026-12-10'}], qj.start_time_of))
    out.append(('start_time_of', [{'startColumn': ' 開始 '}, row], qj.start_time_of))
    out.append(('finish_time_of', [{'finishColumn': '\t終了\n'}, row], qj.finish_time_of))
    out.append(('start_time_of', [{'startColumn': ' ｋ '}, {'K': '2026-12-10'}], qj.start_time_of))
    out.append(('take_columns', [{}, {}], qj.take_columns))
    out.append(('start_time_of', [{'startColumn': 'k'}, {'K': '2026-12-10'}], qj.start_time_of))
    out.append(('start_time_of', [{'startColumn': 'k'}, {'k': '', 'K': '2026-12-10'}], qj.start_time_of))
    out.append(('start_time_of', [{'startColumn': 'ｋ'}, {'k': '2026-12-10'}], qj.start_time_of))
    out.append(('start_time_of', [{'startColumn': 'k'}, None], qj.start_time_of))
    out.append(('start_time_of', [None, {'k': '2026-12-10'}], qj.start_time_of))
    return out


def _sr_revision(rows):
    """共有の予定の写しの改訂番号（`schedule_sync._read_revision_only`）。表が無い・列が無いは 0。"""
    import sqlite3
    from backend import schedule_sync
    c = sqlite3.connect(':memory:')
    if rows == 'nocol':
        c.execute('CREATE TABLE [スケジュールメタ] ([別] INTEGER)')
        c.execute('INSERT INTO [スケジュールメタ] VALUES (5)')
    elif rows is not None:
        c.execute('CREATE TABLE [スケジュールメタ] ([改訂番号] INTEGER, [最終更新者ID] TEXT, [最終更新日時] DATETIME)')
        for r in rows:
            c.execute('INSERT INTO [スケジュールメタ] ([改訂番号]) VALUES (?)', r)
    return schedule_sync._read_revision_only(c)


def _sr_cases():
    out = []
    cal = [[1, '', '曜日', 1, None, 1, '08:00', '17:00', 0, 1], [2, '設備A', '曜日', 1, None, 1, '09:00', '12:00', 0, 1], [3, ' 設備ａ ', '曜日', 2, None, 1, '09:00', '12:00', 1, 1],
           [4, '設備A', '特異日', None, '2026-12-14', 0, None, None, 0, 1], [5, '設備A', '曜日', 3, None, 1, '08:00', '17:00', 0, 0], [6, '設備A', '曜日', 4, None, 1, '08:00', '17:00', 0, None],
           [7, '設備B', '曜日', 1, None, 1, '08:00', '17:00', 0, 1], [8, None, '曜日', 5, None, 1, '08:00', '17:00', 0, 1], [9, '', '特異日', None, '2026-12-15', 0, None, None, 2, '0'],
           [12, '0', '曜日', 0, None, 1, '08:00', '17:00', 0, 1], [13, '設備A', '曜日', 6, None, 1, '08:00', '17:00', 0, ''], [14, '設備A', '曜日', 6, None, 1, '08:00', '17:00', 1, 'x'],
           [10, '設備A', '曜日', 2, None, 1, '13:00', '17:00', 1, 1], [11, '設備A', '曜日', 2, None, 1, '07:00', '08:00', 0, 1.0]]
    for eq in ('設備A', '設備Ａ', ' 設備a ', '', None, '設備B', '無い設備', 0):
        out.append(('calendar_rows', [cal, eq], _sr_calendar))
    out.append(('calendar_rows', [None, '設備A'], _sr_calendar))
    out.append(('calendar_rows', [[], ''], _sr_calendar))
    stops = [['設備A', '刃組', 30, 1], ['*', '清掃', 15.5, 1], ['設備A,設備B', '点検', 45, 1], ['設備B、設備C', '給油', 10, 1], ['設備A', '休止', 5, 0], ['設備A', '無値', None, 1],
             ['', '空対象', 9, 1], [' 設備ａ ', '全角', 20, 1], ['設備C', '刃組', 99, 1], ['設備D', ' 空白名 ', 7, None], ['設備E', '零', 0, 1], ['設備F', '共通', 11, 1], ['*', '共通', 22, 1], ['*', '共通2', 33, 1], ['設備G', '共通2', 44, 1]]
    for eq in ('設備A', '設備Ａ', '設備B', '設備C', '設備D', '設備E', '設備F', '設備G', '', None, '無い設備'):
        for nm in ('刃組', '清掃', '点検', '給油', '休止', '無値', '空対象', '全角', '空白名', ' 刃組 ', '零', '共通', '共通2', '無い', '', None):
            out.append(('stop_reason_standard_minutes', [stops, eq, nm], _sr_stop))
    out += _sr_shift_cases()
    out += _sr_plan_cases()
    out += _sr_eq_cases()
    out += _sr_lfo_cases()
    out += _sr_backup_cases()
    out.append(('stop_reason_standard_minutes', [None, '設備A', '刃組'], _sr_stop))
    out.append(('stop_reason_standard_minutes', [[], '設備A', '刃組'], _sr_stop))
    for rows in (None, 'nocol', [], [[0]], [[7]], [[None]], [[12], [99]], [[None], [5]], [[3.5]], [['9']], [[-2]], [[2000000000000]]):
        out.append(('revision_of', [rows], _sr_revision))
    for stored in (None, '', ' ', '*', ' * ', '設備A', '設備A,設備B', '設備A、設備B', ' 設備A , 設備B ', '*,設備A', '設備A,*', ',,', '設備ａ'):
        for eq in ('設備A', '設備Ａ', 'x', '', None):
            out.append(('stop_equipment_matches', [stored, eq], _sr_stop_matches))
    return out


def _sv_rows(n, seed):
    """予定表の1行（23列）のばらつき。明細の字は読めるもの・読めないもの・空を混ぜる。"""
    import random
    rnd = random.Random(seed)
    pick = rnd.choice
    details = ['', None, '{}', '{"lotNo": "d1", "castingNo": "c1", "mfgMaterial": "m1"}', '{"lotNo": " ａ ", "mfgMaterial": "ｍ"}', '{', '[]', '5', '{"castingNo": 0}', '{"lotNo": 0, "mfgMaterial": " x "}', 'null']
    out = []
    for _ in range(n):
        r = [None] * 23
        r[0] = pick([1, 2, 'x', None])
        r[1] = pick(['設備A', '', None, 5])
        r[2] = pick([0, 1, 2.5, None])
        r[3] = pick(['作業', '設備停止', 'コメント', None])
        r[4] = pick(['L1', 'ｌ２', '', None, ' L3 ', 0, 7])
        r[5] = pick(['I1', None, ''])
        r[6] = pick(['C1', 'ｃ２', '', None, ' ', 0])
        r[7] = pick(['題', '', None])
        r[8] = pick(details)
        r[9] = pick([None, '2026-12-10T08:00'])
        r[10] = pick([None, 30, 45.5, 0])
        r[11] = pick(['予定', '着手', '完了', '取消', None])
        r[12] = pick([None, '', 'rec1'])
        r[13] = pick([None, '備考', ''])
        r[15] = pick([None, '', '2026-12-10T08:00', '2026-12-10 08:00:01', 5])
        r[16] = pick([None, '', '2026-12-11T09:30:00', 0])
        r[17] = pick([None, 'u1', 5, ''])
        r[18] = pick([None, None, 1, 2, 0])
        r[19] = pick([None, 'u0', 0, 7])
        r[20] = pick([None, 'pc0', ''])
        r[21] = pick([None, 'pc1', ''])
        out.append(r)
    return out


def _sv_entries(n, seed):
    """画面へ渡す前の予定の並び（実績・手入力・見積・親子・時刻の字）。"""
    import random
    rnd = random.Random(seed)
    pick = rnd.choice
    out = []
    ests = [None, {}, {'minutes': 30}, {'minutes': 45.5}, {'minutes': None}, {'minutes': 'x'}, 5, {'minutes': True}, {'minutes': 0}]
    for _ in range(n):
        es = []
        for i in range(1, rnd.randint(1, 5) + 1):
            e = {'id': i, 'kind': pick(['作業', '設備停止']), 'state': pick(['予定', '着手', '完了', '取消']), 'storedState': pick(['予定', '着手']),
                 'plannedStart': pick([None, '', '2026-12-10T08:00', '2026-12-10T21:30', '2026-12-11T01:00', 'zz', 5]),
                 'plannedEnd': pick([None, '2026-12-10T09:00']), 'startsInMinutes': pick([None, 5, 0]), 'shift': pick([None, '日勤']),
                 'workDate': pick([None, '2026-12-10']), 'actualRecordId': pick([None, '', 'ar']), 'equipment': '設備A', 'estimate': pick(ests)}
            if rnd.random() < 0.5:
                e['actual'] = pick([None, {}, {'startAt': pick(_SE_TIMES), 'endAt': pick([None, ''] + _SE_TIMES), 'id': pick(['', 'r%d' % i, None]), 'startFrom': pick(['', '開始判定', None])},
                                    {'startAt': pick(_SE_TIMES), 'endAt': pick(_SE_TIMES)}, {'startAt': 5, 'endAt': 6}, {'endAt': pick(_SE_TIMES)}])
            else:
                e['actual'] = None
            if rnd.random() < 0.5:
                e['manual'] = pick([None, {}, {'startAt': pick(_SE_TIMES), 'endAt': pick(_SE_TIMES)},
                                    {'startAt': pick(_SE_TIMES), 'endAt': pick(_SE_TIMES), 'source': pick(['', '開始で自動', None]), 'endFrom': pick(['', '実績データ', '手入力', None]), 'by': pick(['', 'u', None, 5])},
                                    {'startAt': '2026-12-10T08:00'}, {'endAt': '2026-12-10T09:00'}])
            if rnd.random() < 0.2:
                e['finishedAt'] = pick(_SE_TIMES)
            if rnd.random() < 0.3:
                e['parentId'] = pick([None, 1, 2, 3, 9, 'x'])
            if rnd.random() < 0.15:
                e['shiftDayOffset'] = pick([0, 1, -1, None])
            es.append(e)
        out.append(es)
    return out


def _sv_wrap(fn):
    def call(*args):
        import copy
        a = copy.deepcopy(list(args))
        try:
            return fn(*a)
        except (ValueError, TypeError, AttributeError, KeyError):
            return 'Err'
    return call


def _sv_record_key(detail, r):
    k = schedule_calc._record_key(detail, r)
    return None if k is None else list(k)


def _sv_entry(r):
    e, d = schedule_calc._entry_of_row(r)
    return [e, d]


def _sv_finalize(entries, now):
    schedule_calc._finalize_actuals(entries, datetime.datetime.fromisoformat(now))
    return entries


def _sv_view(e, actual, now):
    return schedule_calc._actual_view(e, actual, datetime.datetime.fromisoformat(now))


def _sv_dates(entries, spec, glob):
    schedule_calc._assign_work_dates(entries, spec, glob)
    return entries


def _sv_parents(entries):
    schedule_calc._copy_parent_times(entries)
    return entries


def _sv_shifts():
    """勤務形態の行の組（行は [勤務ID, 設備名, 名称, 開始, 終了, 表示順, 有効, 日付補正]）。日跨ぎ・補正の値・設備別と全体を含む。"""
    day = [1, '設備A', '日勤', '07:00', '19:00', 1, 1, 0]
    night = [2, '設備A', '夜勤', '19:00', '07:00', 2, 1, -1]
    return {
        'empty': ([], []),
        'two': ([day, night], []),
        'glob': ([], [day, night]),
        'night_plus': ([[2, '設備A', '夜勤', '19:00', '07:00', 2, 1, 1]], []),
        'no_off': ([[2, '設備A', '夜勤', '19:00', '07:00', 2, 1, None]], []),
        'short_row': ([[2, '設備A', '夜勤', '19:00', '07:00']], []),
        'spec_over_glob': ([day], [night]),
        'bad_time': ([[1, '設備A', 'x', 'zz', '07:00', 1, 1, 0]], []),
        'wide': ([[1, '設備A', '3直', '23:00', '07:00', 1, 1, -2]], []),
    }


def _sv_cases():
    out = []
    rows = _sv_rows(400, 11)
    for r in rows:
        try:
            d = json.loads(r[8]) if r[8] else {}
        except Exception:
            d = {}
        out.append(('record_key', [d if isinstance(d, dict) else {}, r], _sv_wrap(_sv_record_key)))
        out.append(('entry_of_row', [r], _sv_wrap(_sv_entry)))
    entry_sets = _sv_entries(500, 12)
    nows = ['2026-12-10T10:00:00', '2026-12-10T08:00:30', '2026-12-09T23:59:59']
    for i, es in enumerate(entry_sets):
        out.append(('finalize_actuals', [es, nows[i % 3]], _sv_wrap(_sv_finalize)))
        out.append(('copy_parent_times', [es], _sv_wrap(_sv_parents)))
        for name, (sp, gl) in _sv_shifts().items():
            if i % 5 == sum(map(ord, name)) % 5 or i < 6:
                out.append(('assign_work_dates', [es, sp, gl], _sv_wrap(_sv_dates)))
        for e in es[:2]:
            out.append(('actual_view', [dict(e, actual=None), e.get('actual'), nows[i % 3]], _sv_wrap(_sv_view)))
    # 同じ ID の親が2行ある並び（後ろの行が親になる）
    dup = [{'id': 1, 'plannedStart': 'A', 'plannedEnd': 'a', 'startsInMinutes': 1, 'shift': 's1', 'workDate': 'w1', 'shiftDayOffset': 1},
           {'id': 1, 'plannedStart': 'B', 'plannedEnd': 'b', 'startsInMinutes': 2, 'shift': 's2', 'workDate': 'w2'}, {'id': 2, 'parentId': 1}, {'id': 3, 'parentId': 2}]
    out.append(('copy_parent_times', [dup], _sv_wrap(_sv_parents)))
    # 意図して組んだ実績の見せ方（着手・完了・手入力の全道）
    for state in ('着手', '完了', '予定'):
        for actual in (None, {}, {'startAt': '2026-12-10T08:00', 'startFrom': '開始判定'}, {'startAt': '2026-12-10T08:00', 'endAt': '2026-12-10T09:30'}, {'startAt': '2026-12-10T08:00:00.5', 'endAt': '2026-12-10T08:00:00.25'},
                       {'startAt': '2026-12-10T11:00', 'endAt': '2026-12-10T09:00'}, {'startAt': 'zz', 'endAt': '2026-12-10T09:00'}, {'startAt': '2026-12-10T11:00'}):
            for est in (None, {'minutes': 90}, {'minutes': 90.04}, {'minutes': 'x'}, {'minutes': None}, 3):
                for manual in (None, {'startAt': '2026-12-10T08:00', 'endAt': '2026-12-10T08:20', 'endFrom': '実績データ', 'by': 'u'}, {'startAt': '2026-12-10T08:00', 'endAt': '2026-12-10T08:20'}):
                    e = {'id': 1, 'state': state, 'estimate': est, 'manual': manual}
                    out.append(('actual_view', [e, actual, '2026-12-10T10:00:00'], _sv_wrap(_sv_view)))
    work = [{'id': 1, 'kind': '作業', 'lotNo': 'L1', 'castingNo': 'C1', 'detail': {'mfgMaterial': 'M1'}}, {'id': 2, 'kind': '作業', 'lotNo': 'L2', 'castingNo': 'C2', 'detail': {'lotNo': 'ｌ２', 'mfgMaterial': 'M2'}},
            {'id': 3, 'kind': '設備停止', 'lotNo': 'L3'}, {'id': 4, 'kind': '作業', 'lotNo': 'L4', 'unplanned': True}, {'id': 5, 'kind': '作業', 'lotNo': 'L5', 'parentId': 1},
            {'id': 6, 'kind': '作業', 'lotNo': 'L6', 'castingNo': 'C6', 'detail': {'mfgMaterial': 'M6'}}, {'id': 7, 'kind': '作業', 'lotNo': 'L6', 'castingNo': 'C7', 'detail': None}]
    work = work + [{'id': 1, 'kind': '作業', 'lotNo': 'L8'}, {'id': '8', 'kind': '作業', 'lotNo': 'L8'}]
    for pid in (None, '', 1, '2', 3, 4, 5, 99, 0, 8):
        out.append(('find_plan_target', [work, pid, '', '', ''], _sv_wrap(lambda es, a, b, c, d: schedule_calc.find_plan_target(es, a, b, c, d))))
    for lot in ('L1', 'ｌ1', ' l2 ', 'L3', 'L4', 'L6', '', None, 'L9', 'L8'):
        for cast in ('', 'C1', 'C2', 'c６', 'C9'):
            for mat in ('', 'M1', 'M2', 'ｍ6', 'M9'):
                out.append(('find_plan_target', [work, '', lot, cast, mat], _sv_wrap(lambda es, a, b, c, d: schedule_calc.find_plan_target(es, a, b, c, d))))
                out.append(('find_plan_target', [work, None, lot, cast, mat], _sv_wrap(lambda es, a, b, c, d: schedule_calc.find_plan_target(es, a, b, c, d))))
    return out


def _sx_cases():
    out = []
    raws = [None, '', '{}', '[]', '{', 'null', '5', '{"at": "2026-12-10T08:00"}', '{"at": ""}', '{"at": "x", "by": "u", "pc": "p"}', '{"at": "2026-12-10T08:00", "by": 5, "pc": null}',
            '{"at": 0}', '[{"at": 1}]', ' {"at": "a"} ', 0, {'at': 'a'}, ['x'], 'NaN']
    out += [('start_flag', [r], schedule_calc.start_flag) for r in raws]
    skips = [None, '', '[]', '{}', '[', '[{"stopId": 1, "prevId": 2}]', '[{"stopId": "3", "prevId": 4.9}, {"stopId": 5}]', '[{"stopId": " 7 ", "prevId": true}, 5, "x", null, {"stopId": null, "prevId": 1}]',
             '[{"stopId": "1_0", "prevId": "２"}, {"stopId": "a", "prevId": 1}, {"stopId": [], "prevId": 1}]', '[{"stopId": -1, "prevId": 0}]', 0, ['a']]
    out += [('stop_skips', [r], schedule_calc.stop_skips) for r in skips]
    cur = [{'stopId': 1, 'prevId': 2}, {'stopId': 3, 'prevId': 4}]
    for sid, pid in ((1, 2), ('1', 2.0), (9, 9), (None, 1), ('x', 1), (1, None), (True, 2), ('３', '４'), (1.5, 2.9), ('', 1), ([], 1), (' 1 ', ' 2 ')):
        for on in (True, False):
            for c in (cur, [], None):
                out.append(('stop_skips_merge', [c, sid, pid, on], _sx_merge))
    ents = [{'kind': '作業', 'state': '予定'}, {'kind': '設備停止', 'state': '予定', 'parentId': 1}, {'kind': 'コメント', 'state': '予定'}, {'kind': '設備停止', 'state': '着手'},
            {'kind': '作業', 'state': '完了'}, {'kind': '設備停止', 'state': '予定', 'unplanned': True}]
    for e in ents:
        for actual in (None, {}, {'id': 'r1', 'endAt': None, 'status': '作業中', 'key': 'k', 'startAt': None}):
            for raw in ('{"at": "2026-12-10T08:00", "by": "u", "pc": 3}', '', '{"at": ""}', '{"at": "2026-12-10T09:00"}'):
                out.append(('apply_start_flag', [e, actual, raw], _sx_apply))
    for k, (es, mins) in enumerate(_sx_scenarios(250, 20261211) + _sx_chains()):
        out.append(('strict_top', [es, _SE_NOW, mins], _sx_top))
        out.append(('progress_caps', [es, _SE_NOW, mins], _sx_caps))
        ids = [e['id'] for e in es] + [99]
        for tid in (ids if k % 3 == 0 or k >= 250 else ids[:2] + [99]):
            out.append(('strict_start_plan', [es, _SE_NOW, mins, tid], _sx_plan))
            for act in ('start', 'end') if k % 2 == 0 or k >= 250 else ('end', 'zzz'):
                out.append(('progress_plan', [es, _SE_NOW, mins, tid, act], _sx_prog))
    return out


def cases():
    tn = [('normalize_equipment_name', [v], textnorm.normalize_equipment_name) for v in _TEXTS] + \
         [('search_fold', [v], textnorm.search_fold) for v in _TEXTS]
    fl = [('flag_of', [v], flags.flag_of) for v in _FLAGS] + \
         [('text_or', [x, 'enabled'], flags.text_or) for x in
          ({'enabledText': '無効', 'enabled': True}, {'enabled': False}, {}, {'enabledText': None, 'enabled': 1}, {'enabledText': ''})]
    dt = [('sort_key', [v], datetext.sort_key) for v in _SORT] + \
         [('to_date', [v], datetext.to_date) for v in _DATES] + \
         [('to_minutes', [v], datetext.to_minutes) for v in _TIMES] + \
         [('to_datetime', [v], datetext.to_datetime) for v in _DT] + \
         [('to_datetime', [v, t], datetext.to_datetime) for v, t in _DT_TIME]
    rx = [('risk', [p], safe_regex.risk) for p in _REGEX]
    ne = [('compile_expr', [s, xs], _expr) for s, xs in _EXPR]
    rc = [('prefixed_field', [f, p], rule_cells.prefixed_field) for f, p in _PREFIX] + \
         [('normalize_conditions', [c], lambda c: rule_cells.normalize_conditions(c, _field_ok)) for c in _CONDS] + \
         [('normalize_cols', [c], lambda c: rule_cells.normalize_cols(c, _field_ok)) for c in _COLS] + \
         [('table_cols', [['材質'], [{'conditions': [{'field': '板厚'}, {'field': '材質'}]}, {'conditions': None}, {}]],
           lambda s, r: rule_cells.table_cols(s, r, _field_ok))]
    so = [('num_of', [v], sort_order.num_of) for v in _NUMS] + \
         [('date_key', [v], sort_order.date_key) for v in _DATEKEYS] + \
         [('classify', [v], sort_order.classify) for v in _NUMS + _DATEKEYS + _NATURAL] + \
         [('natural_key', [v], sort_order.natural_key) for v in _NATURAL] + \
         [('normalize_spec', [x], sort_order.normalize_spec) for x in _SPECS] + \
         [('spec_json', [x], sort_order.spec_json) for x in _SPECS] + \
         [('describe', [x], sort_order.describe) for x in _SPECS] + \
         [('value_key', [sp, v], sort_order.value_key) for sp in (None, {'natural': True}) for v in _NUMS + _DATEKEYS + _NATURAL] + \
         [('bucket_rank', [sp, v], sort_order.bucket_rank) for sp in (None, {'buckets': ['text', 'empty']}) for v in _NUMS[:12]] + \
         [('format_value', [sp, v], sort_order.format_value) for sp, vs in _FMT for v in vs] + \
         [('rule_test', [c, _ROW, '厚'], sort_order.rule_test) for c in _RULE_CONDS] + \
         [('rule_match', [r, _ROW, '厚'], sort_order.rule_match) for r in _RULE_ROWS] + \
         [('rules_need_formula', [r], sort_order.rules_need_formula) for r in _RULE_ROWS] + \
         [('rule_leaves', [r[0]['conditions']], sort_order.rule_leaves) for r in _RULE_ROWS] + \
         [('display_text', [raw, fmt, rows, _ROW, '厚'], sort_order.display_text) for raw, fmt, rows in
          (('1.5', None, _RULE_ROWS[0]), ('9', {'kind': 'number', 'decimals': 1}, _RULE_ROWS[2]), ('9', {'kind': 'text', 'suffix': 'mm'}, None),
           ('', {'kind': 'number'}, None), ('7', None, [{'text': None, 'conditions': []}]))] + \
         [('order_rows', [_SORT_ROWS, k], lambda rows, keys: [r['id'] for r in sort_order.order_rows(rows, keys, lambda r, k: r.get(k['col']))])
          for k in _SORT_KEYS]
    fs = [('safe_filters', [f, _TABLE_COLS, ['計']], filter_sql.safe_filters) for f in _FILTERS] + \
         [('build_filter_where', [filter_sql.safe_filters(f, _TABLE_COLS, ['計']), t, {'計': '(A+B)'}],
           lambda f, t, e: filter_sql.build_filter_where(f, _today(t), e)) for f in _FILTERS for t in _TODAYS[:1]] + \
         [('cutoff_date', [op, v, t], lambda op, v, t: filter_sql.cutoff_date(op, v, _today(t)))
          for op in filter_sql.RELATIVE_OPS for v in ('0', '1', '12', '25', ' 3.9 ', 'x') for t in _TODAYS] + \
         [('date_range', [v], filter_sql.date_range) for v in ('2026-08-01..2026-08-31', '..', '', None, '2026-8-1..', '..2024-02-29', '2026-02-29..x', 'a..b..c')] + \
         [('slice_key', ['[日]', k], filter_sql.slice_key) for k in ('', 'date', 'month', 'year', 'week')] + \
         [('search_filter_where', [_TABLE_COLS, q, f, '2026-03-31', e], lambda cs, q, f, t, e: filter_sql.search_filter_where(cs, q, f, _today(t), e))
          for q, f, e in (('', '', None), (' a ', '', None), ('x', json.dumps(_FILTERS[5], ensure_ascii=False), {'計': 'X'}),
                          ('', [{'column': '計', 'op': 'gt', 'value': '1'}], {'計': '(A*2)'}))] + \
         [('ignored_filter_columns', [f, _TABLE_COLS, ['計']], filter_sql.ignored_filter_columns) for f in _FILTERS]
    pa = [('expand_path', [r], _p_expand) for r in _PRAW] + \
         [('load_local_config', [lo, se], _p_load) for lo in _LOCALS for se in (None, _SEEDS[2])] + \
         [('setting', [lo, se, k], _p_setting) for lo in _LOCALS[:12] + _LOCALS[15:20] for se in _SEEDS for k in _PKEYS] + \
         [('configured_path', [lo, k], _p_configured) for lo in _LOCALS for k in ('db_dir', 'master_db_path', 'records_db_path')] + \
         [('master_db_file', [lo, se, f], _p_master) for lo in _LOCALS for se in (None, _SEEDS[2]) for f in _FILES] + \
         [('resolve_db_file', [r, n], _p_resolve) for r in (None, '', '  ', '/x/y', '/x/y/', '/x/y\\\\', ' /x/y.db ', '/x/M.SQLITE3', '/x/m.Db', '/x/.sqlite3',
                                                              '/x/a.sqlite', '/x/a.txt', 'rel/dir', 'a//b', '/x/./y', '.', '..', '/x/a.') for n in ('master.sqlite3', 'records.sqlite3')]
    lg = [('splitlines', [t], lambda t: t.splitlines()) for t in ('', 'a', 'a\n', 'a\r\nb', 'a\rb', 'a\x0bb\x0cc\x1cd\x1de\x1ef', 'a\x85b', 'a\u2028b\u2029c',
                                                                    '\n\n', 'a\n\nb\n', '\r\n', 'x\u0085', 'a\x00b', '\ufffd\n')] + \
         [('parse_records', [ls], _l_parse) for ls in _LOGLINES] + \
         [('problem_digest', [_DIGEST_LINES, t], _l_digest) for t in (15, 3, 0, 100)] + \
         [('problem_digest', [ls, 15], _l_digest) for ls in _LOGLINES] + \
         [('tail_lines', [c, n], _l_tail) for c, n in ((_HEX('AAAAAAAAAA\nBBBB\nCCCC\n'), 12), (_HEX('AAAAAAAAAA\nBBBB\nCCCC\n'), 100), (_HEX('あいう\nえお\n'), 7),
                                                       (_HEX(''), 5), ('ff00fe0a', 2), ('ff00fe0a', 100), (_BIG, 2 * 1024 * 1024), (_BIG, 100))]
    pa += [('work_dir', [d], _p_workdir) for d in _DBDIRS] + \
          [('install_id', [d], _p_install) for d in ('/data/db', '', 'C:\\\\Users\\\\a', '日本語/db', '/x', 'a b', '\\\\\\\\srv\\\\s')] + \
          [('cloud_sync_hint', [d], paths.cloud_sync_hint) for d in _DBDIRS + [None, 'BOXDRIVE', 'Google　Drive', 'D:\\\\Box\\\\y', 'D:\\\\BOX\\\\y', '/a/box/']] + \
          [('is_network_path', [d], paths.is_network_path) for d in _DBDIRS[1:] + ['', '/x', '//srv/x', '\\\\\\\\srv\\\\x', '///x', 'rel', 'C:\\\\x', 'x//y', '/a/b/..', '.', '\\\\x']]
    ma = [('path_config', [sp], _m_pathconfig) for sp in _PC_SPECS] + \
          [('share_wanted', [m, mp], _m_sharewanted) for m in _MASTER_MODES for mp in _MASTER_PATHS]
    ds = [('data_source_rows', [sp, inc], _m_dsrows) for sp in _DS_SPECS for inc in (False, True)] + \
         [('source_path', [e, cm, lc], _m_dspath) for e in _DS_ONE for cm in _DS_CFGS for lc in (False, True)] + \
         [('dbs_entry', [e], _m_dsentry) for e in ({'key': 'A', 'label': 'a', 'output': 'a.sqlite3', 'share': '', 'purpose': '仕掛', 'listed': True, 'preferred': 'p', 'table': 't', 'filePattern': ''},
                                                   {'key': 'B', 'label': 'b', 'output': '', 'share': 's.sqlite3', 'listed': False, 'table': 't', 'filePattern': '実績_{設備}.db'},
                                                   {'key': 'C', 'label': 'c'}, {'key': 'D', 'label': 'd', 'preferred': '', 'table': '', 'listed': 0, 'purpose': ''})]
    li = [('parse', [r], _li_parse) for r in _LI_RAWS] + \
         [('key_of', [row, cf], _li_key) for row in _LI_ROWS for cf in _LI_CONFS] + \
         [('read', [sp], _li_read) for sp in _LI_READS]
    qj = _qj_cases() + _qj_defs_cases() + _qj_joins_cases()
    return {'textnorm': tn, 'flags': fl, 'datetext': dt, 'safe_regex': rx, 'num_expr': ne, 'rule_cells': rc,
            'sort_order': so, 'filter_sql': fs, 'formula': _formula_cases(), 'paths': pa, 'logs': lg, 'master': ma, 'datasource': ds, 'lot_identity': li, 'query_join': qj,
            'presence': _pc_cases(), 'presence_files': _pf_cases(), 'roles': _rl_cases(), 'access_guard': _ag_cases(), 'edit_levels': _el_cases(), 'load_factor': _lf_cases(), 'schedule_calendar': _cal_cases(), 'schedule_lookback': _lb_cases(), 'schedule_plan': _pe_cases(), 'schedule_placer': _pl_cases(), 'schedule_expand': _ex_cases(), 'schedule_estimate': _es_cases(), 'plan_estimate': _pk_cases(), 'plan_read': _pr_cases(), 'lf_model': _lm_cases(), 'schedule_repo': _sr_cases(), 'schedule_lookup': _lk_cases(), 'schedule_source': _ss_cases(), 'match_io': _mi_cases(), 'pattern_pick': _pp_cases(), 'lot_equipment': _le_cases(), 'plan_response': _prs_cases(), 'line_ops': _lo_cases(), 'access_state': _as_cases(), 'access_repo': _ar_cases(), 'identity': _id_cases(), 'records_plan': _rp_cases(), 'finish_columns': _fc_cases(), 'schedule_snapshot': _sn_cases(), 'schedule_actuals': _act_cases(), 'schedule_state': _st_cases(), 'schedule_unplanned': _un_cases(), 'schedule_settle': _se_cases(), 'schedule_strict': _sx_cases(), 'schedule_view': _sv_cases(), 'storage_calc': _sc_cases(), 'table_def': _td_cases(), 'master_guard': _mg_cases()}



def _plain(v):
    """JSON に書ける形へ。組（tuple）は並び、有限でない数（inf・nan）は `{"$float": "inf"}`（JSON に無いので）、
    割れたサロゲート（JS の字を UTF-16 の単位で切った物・`formula.u16slice`）を持つ字は `{"$u16": [単位…]}`（UTF-8 に書けないので）。"""
    if isinstance(v, str) and any('\ud800' <= c <= '\udfff' for c in v):
        b = v.encode('utf-16-le', 'surrogatepass')
        return {'$u16': [int.from_bytes(b[i:i + 2], 'little') for i in range(0, len(b), 2)]}
    if isinstance(v, float) and v != v:
        return {'$float': 'nan'}
    if isinstance(v, float) and v in (float('inf'), float('-inf')):
        return {'$float': 'inf' if v > 0 else '-inf'}
    if isinstance(v, (list, tuple)):
        return [_plain(x) for x in v]
    if isinstance(v, dict):
        return {k: _plain(x) for k, x in v.items()}
    return v


def table(area):
    """1つの領域の試験表（JSON に書く形）。"""
    return [{'fn': fn, 'args': args, 'want': _plain(run(*args))} for fn, args, run in cases()[area]]


def text(area):
    return json.dumps(table(area), ensure_ascii=False, indent=0, allow_nan=False) + '\n'


if __name__ == '__main__':
    if '--write' in sys.argv:
        OUT.mkdir(parents=True, exist_ok=True)
        for a in cases():
            (OUT / f'{a}.json').write_text(text(a), encoding='utf-8')
        print('書き直しました: ' + ', '.join(f'tests/fixtures/parity/{a}.json' for a in cases()))
    else:
        print({a: len(v) for a, v in cases().items()})
