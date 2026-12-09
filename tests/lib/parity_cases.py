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

from backend import lot_identity  # noqa: E402
from backend import presence  # noqa: E402
from backend import storage_layout  # noqa: E402
from backend.repositories import master_repo  # noqa: E402
from backend import datetext, db_access, filter_sql, flags, master_share, path_config, paths, rule_cells, safe_regex, sort_order, textnorm  # noqa: E402
from backend.dashboard import num_expr  # noqa: E402

# ---- 凍結した表（Python の側を消したので、消す前の答えで固定した領域）--------------------------------------------------
# 表は Python が作る（答えの正は Python）が、移し終えて Python の側を消した単位は作り直せない。その表は**そのまま正**として残し、
# Rust だけが合わせ続ける（`test_parity.py` は在ることと中身が空でないことだけ見る）。
FROZEN = {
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


_ML_LOCKS = [
    None,
    '',
    'not json',
    '[1]',
    '{}',
    '{"expires_at":"2026-12-08T13:01:00"}',
    '{"holder_login":"a","holder_pc":"P","expires_at":"2026-12-08T13:01:00"}',
    '{"holder_login":" a ","holder_pc":" P ","expires_at":"2026-12-08T13:01:00"}',
    '{"holder_login":"a","holder_pc":"P","expires_at":"2026-12-08T13:00:45"}',
    '{"holder_login":"a","holder_pc":"P","expires_at":"2026-12-08T13:00:44"}',
    '{"holder_login":"a","holder_pc":"P","expires_at":"2026-12-08T13:00:45.000001"}',
    '{"holder_login":"a","holder_pc":"P","expires_at":"2026-12-08T13:00:45.9"}',
    '{"holder_login":"a","holder_pc":"P","expires_at":"2026-12-08 13:05:00"}',
    '{"holder_login":"a","holder_pc":"P","expires_at":"2026-12-08T13:01:00Z"}',
    '{"holder_login":"a","holder_pc":"P","expires_at":"2026-12-08T13:01:00+09:00"}',
    '{"holder_login":"a","holder_pc":"P","expires_at":"ゴミ"}',
    '{"holder_login":"a","holder_pc":"P","expires_at":""}',
    '{"holder_login":"a","holder_pc":"P","expires_at":null}',
    '{"holder_login":"a","holder_pc":"P"}',
    '{"holder_login":"","holder_pc":"","expires_at":"2026-12-08T13:01:00"}',
    '{"holder_login":"a","holder_pc":"P","expires_at":"2026-12-09T00:00:00"}',
    '{"holder_login":"日本","holder_pc":"機械","expires_at":"2026-12-08T13:00:46"}',
    '{"token":"x","holder_login":"a","holder_pc":"P","expires_at":"2026-12-08T13:00:45.5"}',
]
_ML_WHO = [('a', 'P'), ('a', 'Q'), ('b', 'P'), ('a', ''), ('', ''), (' a ', ' P '), ('', 'P'), ('日本', '機械')]
_ML_NOWS = ['2026-12-08T13:00:45', '2026-12-08T13:00:45.250000']


def _ml_run(now, lock_text, op, who=('', ''), ttl=None, req=('', '', '', False)):
    """錠の純粋な判定。錠のファイルの字・「いま」を差し込んで本物の関数を呼ぶ（錠は一時の置き場に書き、待たず、合言葉は固定）。"""
    import datetime as _dt
    import tempfile
    import types

    class _Fixed(_dt.datetime):
        @classmethod
        def now(cls, tz=None):
            return cls.fromisoformat(now)

    with tempfile.TemporaryDirectory(prefix='wl-parity-') as d:
        lock = pathlib.Path(d) / 'master.lock.json'
        if lock_text is not None:
            lock.write_text(lock_text, encoding='utf-8')
        saved = (master_share.datetime, master_share._lock_path, master_share._verify_delay_sec, master_share.uuid)
        master_share.datetime = _Fixed
        master_share._lock_path = lambda: lock
        master_share._verify_delay_sec = lambda: 0
        master_share.uuid = types.SimpleNamespace(uuid4=lambda: types.SimpleNamespace(hex='T'))
        try:
            if op == 'expired':
                return master_share._expired(master_share._read_lock())
            if op == 'lock_status':
                return master_share.lock_status()
            if op == 'is_mine':
                return master_share._is_mine(master_share._read_lock(), *who)
            try:
                token = master_share.acquire_lock(who[0], who[1], ttl)
            except master_share.MasterLockHeld as e:
                return ['held', e.holder_login, e.holder_pc, e.remaining]
            assert token == 'T'
            return ['ok', json.loads(lock.read_text(encoding='utf-8'))]
        finally:
            master_share.datetime, master_share._lock_path, master_share._verify_delay_sec, master_share.uuid = saved


def _ml_writes(shared, bp, method, ep):
    saved = master_share.is_shared
    master_share.is_shared = lambda: shared
    try:
        return master_share.writes_master(bp, method, ep)
    finally:
        master_share.is_shared = saved


def _ml_cases():
    out = []
    for now in _ML_NOWS:
        for lk in _ML_LOCKS:
            out += [('expired', [now, lk, 'expired'], _ml_run), ('lock_status', [now, lk, 'lock_status'], _ml_run)]
            out += [('is_mine', [now, lk, a, b], lambda n, l, a, b: _ml_run(n, l, 'is_mine', (a, b))) for a, b in _ML_WHO]
            out += [('acquire', [now, lk, a, b, ttl], lambda n, l, a, b, t: _ml_run(n, l, 'acquire', (a, b), t)) for a, b in _ML_WHO for ttl in (None, 5)]
    for sh in (True, False):
        for bp in ('masters', 'path_config', 'master_tables', 'schedule', 'measurement', 'other', '', None):
            for m in ('GET', 'get', 'POST', 'Put', 'DELETE', '', None):
                for ep in ('', 'masters.dashboard_query', 'path_config.storage_layout_prepare', 'masters.other', None):
                    out.append(('writes_master', ['2026-12-08T13:00:45', sh, bp, m, ep], lambda n, sh, bp, m, ep: _ml_writes(sh, bp, m, ep)))
    return out


_MS_NOW = '2026-12-08T13:00:45'
_MS_STATES = [None, 'norow', {'v': None}, {'v': ''}, {'v': '0'}, {'v': '5'}, {'v': ' 7 '}, {'v': '-3'}, {'v': '+4'}, {'v': '1_0'}, {'v': '1__0'},
              {'v': '_1'}, {'v': '1_'}, {'v': '1.5'}, {'v': 'x'}, {'v': '12abc'}, {'v': '99999999999'}]


def _ms_patch(**kw):
    saved = {k: getattr(master_share, k) for k in kw}
    for k, v in kw.items():
        setattr(master_share, k, v)
    return saved


def _ms_restore(saved):
    for k, v in saved.items():
        setattr(master_share, k, v)


def _ms_fixed(now):
    import datetime as _dt

    class _Fixed(_dt.datetime):
        @classmethod
        def now(cls, tz=None):
            return cls.fromisoformat(now)

    return _Fixed


def _ms_db(path, state):
    import sqlite3
    c = sqlite3.connect(str(path))
    if state is not None:
        c.execute('CREATE TABLE [共有メタ] ([キー] TEXT PRIMARY KEY, [値] TEXT)')
        if state != 'norow':
            c.execute('INSERT INTO [共有メタ] VALUES (?,?)', ['master_revision', state['v']])
    c.commit()
    c.close()


def _ms_run(op, a):
    import tempfile
    with tempfile.TemporaryDirectory(prefix='wl-parity-') as d:
        root = pathlib.Path(d)
        if op == 'revision':
            _ms_db(root / 'm.sqlite3', a[0])
            try:
                return master_share._read_revision(root / 'm.sqlite3', strict=a[1])
            except master_share.MasterShareUnavailable:
                return 'unavailable'
        if op == 'pull':
            force, srev, mrev, found = a
            src, mirror = root / 's' / 'm.sqlite3', root / 'w' / 'm.local.sqlite3'
            saved = _ms_patch(is_shared=lambda: True, source_path=lambda: src, local_path=lambda: mirror,
                              _read_revision=lambda p, strict=False: srev if p == src else mrev,
                              path_exists_safe=lambda p: found, _copy_db=lambda s, t: None, _verify=lambda p: True)
            try:
                return 'copy' if master_share._pull(force=force) else 'skip'
            except master_share.MasterShareUnavailable:
                return 'unavailable'
            finally:
                _ms_restore(saved)
        if op == 'settle':
            pend, found, srev = a
            calls = []

            def _rev(p, strict=False):
                if strict and srev == 'err':
                    raise master_share.MasterShareUnavailable('x')
                return srev if strict else 0
            saved = _ms_patch(pending=lambda: pend or None, source_path=lambda: root / 's.sqlite3', local_path=lambda: root / 'm.sqlite3',
                              path_exists_safe=lambda p: found, _read_revision=_rev, _push=lambda: calls.append('push'),
                              _clear_pending=lambda: calls.append('clear'), _keep_aside=lambda: 'ASIDE')
            try:
                settled, note = master_share._settle_pending()
            except master_share.MasterShareUnavailable:
                return ['unavailable']
            finally:
                _ms_restore(saved)
            return [('push' if calls[:1] == ['push'] else ('aside' if calls == ['clear'] else 'nothing')), settled, note]
        if op == 'mark':
            old, base, err = a
            m = root / 'm.sqlite3'
            if old is not None:
                (root / 'm.sqlite3.unpushed.json').write_text(json.dumps(old), encoding='utf-8')
            saved = _ms_patch(local_path=lambda: m, datetime=_ms_fixed(_MS_NOW))
            try:
                master_share._mark_pending(base, err)
            finally:
                _ms_restore(saved)
            return json.loads((root / 'm.sqlite3.unpushed.json').read_text(encoding='utf-8'))
        if op == 'aside':
            names = []
            saved = _ms_patch(local_path=lambda: root / 'm.sqlite3', datetime=_ms_fixed(a[0]), _copy_db=lambda s, t: names.append(t.name))
            try:
                master_share._keep_aside()
            finally:
                _ms_restore(saved)
            return names[0]
        prev, uid, now = a
        _ms_db(root / 'm.sqlite3', {'v': str(prev)})
        saved = _ms_patch(datetime=_ms_fixed(now))
        try:
            nxt = master_share._bump_revision(root / 'm.sqlite3', uid)
        finally:
            _ms_restore(saved)
        import sqlite3
        c = sqlite3.connect(str(root / 'm.sqlite3'))
        rows = dict(c.execute('SELECT [キー],[値] FROM [共有メタ]').fetchall())
        c.close()
        return [nxt, rows['master_updated_by'], rows['master_updated_at']]


def _ms_cases():
    out = [('revision', [st, strict], lambda s, t: _ms_run('revision', [s, t])) for st in _MS_STATES for strict in (False, True)]
    out += [('pull', [f, s, m, fd], lambda f, s, m, fd: _ms_run('pull', [f, s, m, fd])) for f in (False, True) for s in (0, 3) for m in (0, 3, 4) for fd in (True, False, None)]
    pend = [None, {}, {'base': 5, 'at': 'x'}, {'base': 0}, {'at': 'x'}, {'base': '5'}]
    out += [('settle', [p, fd, r], lambda p, fd, r: _ms_run('settle', [p, fd, r])) for p in pend for fd in (True, False, None) for r in (5, 6, 0, 'err')]
    errs = ['', 'エラー', 'x' * 299, 'x' * 300, 'x' * 301, '日' * 400]
    out += [('mark', [o, b, e], lambda o, b, e: _ms_run('mark', [o, b, e])) for o in (None, {}, {'base': 2, 'at': 'a', 'error': 'b'}, {'at': 'a'}) for b in (0, 7) for e in errs]
    out += [('aside', [n], lambda n: _ms_run('aside', [n])) for n in (_MS_NOW, '2026-01-02T03:04:05.123456', '2026-12-31T23:59:59')]
    out += [('bump', [p, u, n], lambda p, u, n: _ms_run('bump', [p, u, n])) for p in (0, 5, 99) for u in ('', None, 'admin', '日' * 49, '日' * 50, '日' * 51, 'a' * 80) for n in (_MS_NOW, '2026-01-02T03:04:05.5')]
    return out


_MC_NOW = '2026-12-08T13:00:45'


def _mc_make(path, spec):
    """場面の DB を作る。spec: None（作らない）／{'rev': None|'5'|…, 'meta': bool, 'rows': [[k, v]…], 'corrupt': bool}。"""
    import sqlite3
    if spec is None:
        return
    path.parent.mkdir(parents=True, exist_ok=True)
    if spec.get('corrupt'):
        path.write_bytes(b'this is not a sqlite database' * 50)
        return
    c = sqlite3.connect(str(path))
    c.execute('CREATE TABLE t (k TEXT PRIMARY KEY, v TEXT)')
    for k, v in spec.get('rows', []):
        c.execute('INSERT INTO t VALUES (?,?)', [k, v])
    if spec.get('meta'):
        c.execute('CREATE TABLE [共有メタ] ([キー] TEXT PRIMARY KEY, [値] TEXT)')
        if 'rev' in spec:
            c.execute('INSERT INTO [共有メタ] VALUES (?,?)', ['master_revision', spec['rev']])
    c.commit()
    c.close()


def _mc_dump(path):
    import sqlite3
    if not path.exists():
        return None
    try:
        c = sqlite3.connect(str(path))
        names = {r[0] for r in c.execute("SELECT name FROM sqlite_master WHERE type='table'")}
        rows = sorted([list(r) for r in c.execute('SELECT k,v FROM t')]) if 't' in names else None
        meta = dict(c.execute('SELECT [キー],[値] FROM [共有メタ]').fetchall()) if '共有メタ' in names else None
        c.close()
    except Exception:
        return 'unreadable'
    return {'rows': rows, 'meta': meta}


def _mc_run(scn):
    import tempfile
    import time
    import types
    import sqlite3
    with tempfile.TemporaryDirectory(prefix='wl-parity-') as d:
        root = pathlib.Path(d)
        src, mirror = root / 'share' / 'master.sqlite3', root / 'work' / 'master.local.sqlite3'
        _mc_make(src, scn.get('src'))
        _mc_make(mirror, scn.get('mirror'))
        mirror.parent.mkdir(parents=True, exist_ok=True)
        if scn.get('lock') is not None:
            src.parent.mkdir(parents=True, exist_ok=True)
            (src.parent / 'master.lock.json').write_text(scn['lock'], encoding='utf-8')
        if scn.get('pending') is not None:
            pathlib.Path(str(mirror) + '.unpushed.json').write_text(json.dumps(scn['pending']), encoding='utf-8')
        saved = _ms_patch(datetime=_ms_fixed(_MC_NOW), _verify_delay_sec=lambda: 0,
                          uuid=types.SimpleNamespace(uuid4=lambda: types.SimpleNamespace(hex='T')))
        master_share._state.update({'shared': True, 'src': src, 'mirror': mirror, 'revision': 0})
        results = []
        try:
            for op in scn['ops']:
                try:
                    if op[0] == 'pull':
                        results.append(master_share._pull(force=op[1]))
                    elif op[0] == 'push':
                        results.append(master_share._push())
                    elif op[0] == 'settle':
                        results.append(list(master_share._settle_pending()))
                    elif op[0] == 'acquire':
                        results.append(master_share.acquire_lock(op[1], op[2]))
                    else:
                        cyc = master_share._Cycle(op[1], op[2]).begin()
                        if op[3]:
                            time.sleep(0.03)
                            c = sqlite3.connect(str(mirror))
                            c.execute('INSERT OR REPLACE INTO t VALUES (?,?)', ['cyc', 'x'])
                            c.commit()
                            c.close()
                        results.append([cyc.end(op[4]), cyc.notice])
                except master_share.MasterLockHeld as e:
                    results.append(['held', e.holder_login, e.holder_pc, e.remaining])
                except master_share.MasterShareUnavailable:
                    results.append(['unavailable'])
                except Exception:
                    results.append(['error'])
        finally:
            _ms_restore(saved)
        lock = src.parent / 'master.lock.json'
        pend = pathlib.Path(str(mirror) + '.unpushed.json')
        state = {'src': _mc_dump(src), 'mirror': _mc_dump(mirror),
                 'lock': json.loads(lock.read_text(encoding='utf-8')) if lock.exists() else None,
                 'pending': json.loads(pend.read_text(encoding='utf-8')) if pend.exists() else None,
                 'asides': sorted(p.name for p in mirror.parent.glob('master.unpushed.*.sqlite3')),
                 'tmps': sorted(p.name for q in (src.parent, mirror.parent) if q.exists() for p in q.glob('*.tmp'))}
        return json.loads(json.dumps([results, state], ensure_ascii=False).replace(json.dumps(str(mirror.parent))[1:-1], '<WORK>'))


def _mc_db(rev=None, meta=True, rows=(('a', '1'),), **kw):
    spec = {'rows': [list(r) for r in rows], 'meta': meta}
    if rev is not None:
        spec['rev'] = rev
    spec.update(kw)
    return spec


def _mc_cases():
    s5, s6, m5 = _mc_db('5', rows=(('a', 'share'),)), _mc_db('6', rows=(('a', 'share6'),)), _mc_db('5', rows=(('a', 'mine'),))
    live = '{"token":"Z","holder_login":"b","holder_pc":"Q","expires_at":"2026-12-08T13:01:00"}'
    mine = '{"token":"Z","holder_login":"a","holder_pc":"P","expires_at":"2026-12-08T13:01:00"}'
    dead = '{"token":"Z","holder_login":"b","holder_pc":"Q","expires_at":"2026-12-08T13:00:00"}'
    base = lambda **k: dict({'src': s5, 'mirror': m5, 'lock': None, 'pending': None}, **k)  # noqa: E731
    out = []
    add = lambda name, **k: out.append(('scenario', [name, k], lambda n, k: _mc_run(k)))  # noqa: E731
    for name, k in [
        ('pull同じ番号', dict(ops=[['pull', False]])),
        ('pull番号が違う', dict(src=s6, ops=[['pull', False]])),
        ('pull強制', dict(ops=[['pull', True]])),
        ('pull共有に無い', dict(src=None, ops=[['pull', False]])),
        ('pull共有に無い強制', dict(src=None, ops=[['pull', True]])),
        ('pull共有が壊れ', dict(src=_mc_db(corrupt=True), mirror=_mc_db('0'), ops=[['pull', True]])),
        ('pull写しが無い', dict(mirror=None, ops=[['pull', False]])),
        ('push', dict(ops=[['push']])),
        ('push共有に無い', dict(src=None, ops=[['push']])),
        ('push写しが壊れ', dict(mirror=_mc_db(corrupt=True), ops=[['push']])),
        ('settle印なし', dict(ops=[['settle']])),
        ('settle土台が同じ', dict(pending={'base': 5, 'at': 'x', 'error': 'e'}, ops=[['settle']])),
        ('settle共有が進んだ', dict(src=s6, pending={'base': 5, 'at': 'x', 'error': 'e'}, ops=[['settle']])),
        ('settle共有に無い', dict(src=None, pending={'base': 5, 'at': 'x', 'error': 'e'}, ops=[['settle']])),
        ('settle番号が読めない', dict(src=_mc_db('x'), pending={'base': 5, 'at': 'x', 'error': 'e'}, ops=[['settle']])),
        ('settle共有が壊れ', dict(src=_mc_db(corrupt=True), pending={'base': 0, 'at': 'x', 'error': 'e'}, ops=[['settle']])),
        ('acquire空', dict(ops=[['acquire', 'a', 'P']])),
        ('acquire他人', dict(lock=live, ops=[['acquire', 'a', 'P']])),
        ('acquire自分', dict(lock=mine, ops=[['acquire', 'a', 'P']])),
        ('acquire切れ', dict(lock=dead, ops=[['acquire', 'a', 'P']])),
        ('acquire名乗れない', dict(lock=mine, ops=[['acquire', 'a', '']])),
        ('cycle変更なし', dict(ops=[['cycle', 'a', 'P', False, 'u']])),
        ('cycle変更あり', dict(ops=[['cycle', 'a', 'P', True, 'u']])),
        ('cycle共有が進んでいる', dict(src=s6, ops=[['cycle', 'a', 'P', True, 'u']])),
        ('cycle他人の錠', dict(lock=live, ops=[['cycle', 'a', 'P', True, 'u']])),
        ('cycle印あり送り直す', dict(pending={'base': 5, 'at': 'x', 'error': 'e'}, ops=[['cycle', 'a', 'P', True, 'u']])),
        ('cycle印あり控え', dict(src=s6, pending={'base': 5, 'at': 'x', 'error': 'e'}, ops=[['cycle', 'a', 'P', True, 'u']])),
        ('cycle共有に無い', dict(src=None, ops=[['cycle', 'a', 'P', True, '日本語' * 20]])),
        ('cycle2回', dict(ops=[['cycle', 'a', 'P', True, 'u'], ['cycle', 'a', 'P', True, 'v']])),
        ('cycle番号なしの写し', dict(src=_mc_db(None, meta=False), mirror=_mc_db(None, meta=False), ops=[['cycle', 'a', 'P', True, 'u']])),
    ]:
        add(name, **base(**k))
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
            'presence': _pc_cases(), 'presence_files': _pf_cases(), 'roles': _rl_cases(), 'storage_calc': _sc_cases(), 'master_lock': _ml_cases(), 'master_sync': _ms_cases(), 'master_cycle': _mc_cases()}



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
