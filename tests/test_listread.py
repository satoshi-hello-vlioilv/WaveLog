# -*- coding: utf-8 -*-
"""一覧の見せ方とフィルタを読む GET 8本（Rust・§9.780）が、動いている入口で答える。

答えの中身（壊れた値・古い表の移し替えを含む）は凍結した試験表（`tests/fixtures/parity/list_read.json`）が見る。ここは**口のつなぎ**:
  1. 同じマスタを読んだ Python 版の写し（`tests/lib/list_read_oracle.py`）と、答えの中身が同じ（引数の字が正しく届く）
  2. 対象（target）が要る口は、無ければ400と理由・この端末の「表示列の編集」が応答に載る
  3. Flask に読む口が無い・読み手のためだけに在った用意の口（`/__core/*/ensure`）も無い
"""
import os, sys, json, sqlite3, tempfile, urllib.error, urllib.parse, urllib.request
from pathlib import Path

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
sys.path[:0] = [ROOT, os.path.join(ROOT, 'tests', 'lib')]
from backend.db_access import connect                      # noqa: E402
import list_read_oracle as lo                              # noqa: E402

B = 'http://127.0.0.1:5029'
U = 'lr%d' % os.getpid()
EQ, T = '設備' + U, 'list:D:＃ %+' + U
R = []


def rec(n, ok, d=''):
    R.append(bool(ok)); print(('PASS' if ok else 'FAIL') + ': ' + n + (' -- ' + str(d)[:400] if d else ''))


def http(path, q=None, body=None):
    url = B + path + ('?' + urllib.parse.urlencode(q) if q else '')
    data = None if body is None else json.dumps(body, ensure_ascii=False).encode()
    try:
        with urllib.request.urlopen(urllib.request.Request(url, data, {'Content-Type': 'application/json'}), timeout=60) as r:
            return r.status, json.loads(r.read())
    except urllib.error.HTTPError as e:
        try:
            return e.code, json.loads(e.read() or b'{}')
        except ValueError:
            return e.code, {}


try:
    http('/api/access-mode', body={'mode': 'edit'})
    for path, body in (
            ('/api/schedule-column-master', {'equipment': EQ, 'columns': ['区分', '幅']}), ('/api/schedule-content-master', {'equipment': EQ, 'items': ['材質']}),
            ('/api/column-layout-master', {'target': T, 'order': ['幅', '区分'], 'widths': {'幅': 90}, 'hidden': ['区分'], 'rules': {'区分': U}}),
            ('/api/column-preset-master', {'target': T, 'name': U, 'body': {'order': ['幅']}}), ('/api/display-rule-master', {'name': U, 'rows': [{'conditions': [], 'text': 'なし'}]}),
            ('/api/filter-presets', {'name': U, 'db': U, 'table': 'T', 'filters': [{'column': '幅', 'op': 'eq', 'value': '1'}]}),
            ('/api/sort-presets', {'name': U, 'db': U, 'table': 'T', 'sorts': [{'column': '幅', 'dir': 'desc'}]}), ('/api/list-view-master', {'target': T, 'rowGap': 5})):
        code, j = http(path, body=dict(body, user_id=U))
        rec(f'前提: {path} へ書ける', code == 200, j if code != 200 else '')
    # ---- 1. 同じマスタを読んだ写しと同じ ----
    code, f = http('/api/filter-presets', {'db': U, 'table': 'T', 'user': U})
    snap = Path(tempfile.mkdtemp()) / 'm.sqlite3'
    src, dst = sqlite3.connect('file:%s?mode=ro' % f['master_path'], uri=True), sqlite3.connect(snap)
    src.backup(dst); src.close(); dst.close()
    with connect(snap, True) as c:
        rules = {'rules': lo.display_rules(c), 'options': lo.display_rule_options(c), 'usage': lo.display_rule_usage_all(c),
                 'ops': list(lo.RULE_OPS), 'colors': list(lo.RULE_COLORS), 'table': lo.DISPLAY_RULE_TABLE}
        asks = [('/api/schedule-column-master', {'equipment': EQ}, {'equipment': EQ, 'columns': lo.schedule_columns_for(c, EQ)}),
                ('/api/schedule-content-master', {'equipment': EQ}, {'equipment': EQ, 'items': lo.schedule_content_items_for(c, EQ)}),
                ('/api/column-layout-master', {'target': T, 'user': U}, dict(lo.column_layout_for(c, T), target=T, scope='common', canPersonalize=True)),
                ('/api/column-layout-master', {'all': 1}, {'items': [dict(target=t, **lo.column_layout_for(c, t)) for t in lo.column_layout_targets(c)]}),
                ('/api/display-rule-master', {}, rules), ('/api/list-view-master', {'target': T}, dict(lo.list_view_settings_for(c, T), target=T))]
        presets = [{k: v for k, v in x.items() if k != 'updatedAt'} for x in lo.column_presets(c, T)]
    for path, q, want in asks:
        code, got = http(path, q)
        want = json.loads(json.dumps(want, ensure_ascii=False))
        off = [(k, got.get(k), v) for k, v in want.items() if got.get(k) != v]
        rec(f'{path}（{"・".join(q) or "引数なし"}）: 写しと同じ', code == 200 and got.get('ok') is True and not off, off[:1])
    code, got = http('/api/column-preset-master', {'target': T})
    rec('/api/column-preset-master: 写しと同じ', code == 200 and len(presets) == 1 and [{k: v for k, v in x.items() if k != 'updatedAt'} for x in got['items']] == presets, got)
    one = (f.get('items') or [{}])[0]
    rec('/api/filter-presets: 書いた1件が、日時の字と条件つきで出る', len(f['items']) == 1 and one['name'] == U and one['filters'][0]['column'] == '幅' and 'T' in str(one['updated_at']) and f['user'] == U, f)
    code, got = http('/api/sort-presets', {'db': U, 'table': 'T'})
    rec('/api/sort-presets: 書いた1件が出る', code == 200 and [x['sorts'] for x in got['items']] == [[{'column': '幅', 'dir': 'desc'}]], got)
    # ---- 2. 断りと、この端末でできること ----
    for path in ('/api/column-layout-master', '/api/list-view-master'):
        code, got = http(path)
        rec(f'{path}: 対象が無ければ400と理由', code == 400 and got == {'error': '対象(target)を指定してください。'}, (code, got))
    code, got = http('/api/column-layout-master', {'target': T})
    rec('この端末の「表示列の編集」が応答に載る', {'columnEdit', 'canEditOwnColumns', 'canEditCommonColumns'} <= set(got), sorted(got))
    # ---- 3. 消した物 ----
    left = [n for n in ('columns.py', 'filters.py') if os.path.exists(os.path.join(ROOT, 'backend', 'routes', 'masters', n))]
    doors = {n: http(f'/__core/{n}/ensure', body={'op': 'preset'})[0] for n in ('column-prefs', 'filter-preset', 'list-prefs')}
    rec('Flask の読む口と、用意の口が無い', not left and all(v in (404, 405) for v in doors.values()), (left, doors))
finally:
    for path, key, body in (('/api/filter-presets', 'id', {}), ('/api/sort-presets', 'id', {})):
        for x in http(path, {'db': U, 'user': U})[1].get('items', []):
            http(path + '/delete', body={'id': x[key], 'user_id': U})
    for x in http('/api/column-preset-master', {'target': T})[1].get('items', []):
        http('/api/column-preset-master/delete', body={'id': x['id'], 'target': T, 'user_id': U})
    http('/api/column-layout-master', body={'target': T, 'clear': True, 'user_id': U})
    http('/api/display-rule-master/delete', body={'name': U, 'user_id': U})
    for path, key in (('/api/schedule-column-master', 'columns'), ('/api/schedule-content-master', 'items')):
        http(path, body={'equipment': EQ, key: [], 'user_id': U})
print('合計: %d/%d PASS' % (sum(R), len(R)))
sys.exit(0 if all(R) else 1)
