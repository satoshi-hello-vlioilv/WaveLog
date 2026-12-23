#!/usr/bin/env python3
"""test_dashapi.py: ダッシュボードの API（§9.628。LotScope のグリッドのパネルの移植）。

============================================================
利用者の指示
------------------------------------------------------------
「別リポジトリのLotScopeのダッシュボードがとても優秀なので、その多機能なダッシュボードを移植してください。」
前の生産管理ダッシュボード（稼働状況・自設備・自由集計）は、組み込みのダッシュボードとして作り直す（機能を減らさない）。

ここで固定すること:
 1. 元の並び（測定データ・作業予定・データソース）と役割 → 元の鍵（組み込みは role: で書く）
 2. 組み込みの4つ（標準・稼働状況・自設備・作業時間の分析）が並び、★が無ければ「標準」が開く
 3. **物差し**: 組み込みのパネルのうち、数を返したパネルの数（全部のパネル・理由つき）。5xx は 0
 4. 測定データの列（作業開始・作業時間（分）・設備名…）と特別な段（設備・設備グループ・作業日・直）
 5. 保存: 名前は置き場ごとに1つ・★は置き場ごとに1つ・古い版で直すと 409・消す
 6. 組み込みを外す・戻す／セット／設備グループの作る・直す・消す
 7. 閲覧モードでも数は読める（読むだけの POST）。保存は断る
記録・予定を置いて数を確かめるのは Rust の `desktop/core/tests/dashboard.rs`（決めた中身の写し・止めた「いま」・§9.797）。
**自分が作った行だけ**を片付ける（finally）。
============================================================
"""
import json
import os
import pathlib
import sys
import time
os.environ.setdefault('WAVELOG_CORE_URL', 'http://127.0.0.1:5029')   # 予定の読みが共有の予定の口（Rust・網が立てる入口）を呼ぶ（§9.732）

ROOT = pathlib.Path(__file__).resolve().parent.parent
sys.path.insert(0, str(ROOT))

import apppath  # noqa: F401 `program/` を探索先へ（§9.404）
import app as flask_app                       # noqa: E402 パスを通してから読む
from backend import core_call  # noqa: E402 パスを通してから読む

R = []
client = flask_app.app.test_client()
# 組み込みのダッシュボード（中身は Rust が持つ・§9.795）
BUILTINS = json.loads((ROOT / 'desktop/core/src/dash_builtins.json').read_text(encoding='utf-8'))
TAG = 'DASHAPI'
MINE = '@mine'          # 自設備の印（画面が使用設備に置き換える）


def rec(name, ok, detail=''):
    R.append(bool(ok))
    print(('PASS' if ok else 'FAIL') + ': ' + name + ((' -- ' + str(detail)) if detail else ''))


def store(method, path, body=None):
    """ダッシュボードの口（Rust・§9.795・§9.797）→ (状態, 本文)"""
    st, _h, raw = core_call.call(method, path, body=json.dumps(body, ensure_ascii=False).encode('utf-8') if body is not None else b'',
                                 headers={'Content-Type': 'application/json'})
    return st, json.loads(raw.decode('utf-8') or 'null') or {}


def mode(m):
    r = client.post('/api/access-mode', json={'mode': m})
    return r.status_code == 200


def check_sources():
    _, j = store('GET', '/api/dashboard/sources')
    keys = [x['key'] for x in j.get('items') or []]
    rec('元の並び: 測定データ → 作業予定 → データソース', keys[:2] == ['rec', 'plan'] and any(k.startswith('src:') for k in keys), keys)
    rec('役割 → 元の鍵（仕掛）', str((j.get('roles') or {}).get('仕掛') or '').startswith('src:'), j.get('roles'))
    rec('自設備の印を画面へ渡す', j.get('mine') == MINE)


def check_list():
    _, j = store('GET', '/api/dashboards')
    ids = [x['id'] for x in j.get('items') or [] if x.get('builtin')]
    rec('組み込みの5つが並ぶ（生産の状況が先頭・§9.630 ④）', ids == ['b:home', 'b:status', 'b:standard', 'b:mine', 'b:analysis'], ids)
    rec('★が無ければ組み込みの「生産の状況」が開く（§9.630 ④）', j.get('standardId') == BUILTINS['default'] == 'b:home', j.get('standardId'))
    return [x for x in j.get('items') or [] if x.get('builtin')]


def query(p):
    return store('POST', '/api/dashboard/query', {'panel': p})


def _answered(st, a):
    if st != 200:
        return False
    if 'groups' in a:
        return all('cells' in g for g in a['groups'])
    return 'cells' in a or 'equips' in a


def _as_screen(p, mine):
    """画面と同じ置き換え（自設備＝この端末の使用設備・static/js/dash/dashboard.js）"""
    s = json.dumps(p, ensure_ascii=False).replace(json.dumps(MINE), json.dumps(mine, ensure_ascii=False))
    return json.loads(s)


def check_panels(items):
    """物差し: 組み込みのパネルのうち、数を返したパネルの数（理由つき）。5xx は 0"""
    total, ok, bad, crash, took = 0, 0, [], [], []
    for d in items:
        for p in d['body']['panels']:
            if p.get('visual') == 'slicer':
                continue
            total += 1
            t0 = time.perf_counter()
            st, a = query(_as_screen(p, 'テスト設備A'))
            took.append((time.perf_counter() - t0, f"{d['name']}/{p['title']}"))
            if _answered(st, a):
                ok += 1
            else:
                errs = [g.get('error') for g in a.get('groups') or [] if 'cells' not in g] if 'groups' in a else [a.get('error')]
                bad.append(f"{d['name']}/{p['title']}: {st} {errs}")
            if st >= 500:
                crash.append(p['title'])
    print(f'  物差し: 組み込みのパネル {ok}/{total} が数を返した')
    # 物差し: 数え時間（1回目＝写しを作る・答えの控えなし）。遅い順に5つ
    print('  物差し: 数え時間（遅い順）: ' + ' / '.join(f'{n} {t:.2f}秒' for t, n in sorted(took, reverse=True)[:5]))
    for b in bad:
        print('   - ' + b)
    rec('組み込みのパネルで 5xx は 0', not crash, crash)
    rec('組み込みのパネルはどれも数を返す（理由は上）', ok == total, f'{ok}/{total}')


def check_fields():
    _, j = store('POST', '/api/dashboard/fields', {'source': 'rec'})
    cols = [f['column'] for f in j.get('fields') or []]
    special = [x['column'] for x in j.get('special') or []]
    want = ['作業開始', '作業終了', '作業時間（分）', '設備名', '状態', '品種', '作業日']
    rec('測定データの列（芯の列）', all(c in cols for c in want), [c for c in want if c not in cols])
    rec('特別な段（設備・設備グループ・作業日・直）', special == ['@equip', '@egroup', '@workday', '@shift'], special)


def _mk(name, scope='me', standard=False):
    return store('POST', '/api/dashboards', {'name': name, 'scope': scope, 'standard': standard,
                                             'body': {'rows': 8, 'panels': [{'id': 'a', 'x': 0, 'y': 0, 'w': 4, 'h': 2, 'title': 't', 'visual': 'kpi',
                                                                             'source': 'rec', 'body': {'measures': [{'agg': 'lots'}]}}]}})


def check_save(made):
    st, a = _mk(TAG + '1', standard=True)
    rec('自分だけに置ける（201）', st == 201 and a.get('scope') == 'me', (st, a.get('error')))
    if st != 201:
        return
    made.append(a['id'])
    st2, _ = _mk(TAG + '1')
    rec('同じ置き場に同じ名前は置けない（400）', st2 == 400, st2)
    st3, b = _mk(TAG + '2', standard=True)
    if st3 == 201:
        made.append(b['id'])
    _, j = store('GET', '/api/dashboards')
    stars = [x['id'] for x in j['items'] if x.get('standard') and x['scope'] == 'me']
    rec('★は置き場ごとに1つ（後から立てた物）', stars == [b.get('id')], stars)
    rec('自分の★が開く', j.get('standardId') == b.get('id'), j.get('standardId'))
    path = f"/api/dashboards/{a['id']}"
    st, j = store('PUT', path, {'name': TAG + '1b', 'base_rev': a['rev'] + 5})
    rec('古い版で直すと 409（今の行を返す）', st == 409 and j.get('current'), st)
    rev = next(x['rev'] for x in store('GET', '/api/dashboards')[1]['items'] if x['id'] == a['id'])   # ★を降ろした分も版が上がる
    st, j = store('PUT', path, {'name': TAG + '1b', 'base_rev': rev})
    rec('今の版なら直せる（版が上がる）', st == 200 and j.get('rev', 0) > rev, st)
    # 画面は消すときも持っている版を送る。前は名前が食い違って（rev と base_rev）突き合わせていなかった（§9.795）
    st, _ = store('DELETE', f'{path}?base_rev={rev}')
    rec('ほかの PC が直した後の、古い版での削除は 409（消さない）', st == 409 and any(x['id'] == a['id'] for x in store('GET', '/api/dashboards')[1]['items']), st)


def check_hidden_and_sets(made):
    st, _ = store('PUT', '/api/dashboards-hidden', {'scope': 'me', 'keys': ['analysis']})
    _, j = store('GET', '/api/dashboards')
    rec('組み込みを自分の一覧から外せる', st == 200 and 'b:analysis' not in [x['id'] for x in j['items']]
        and [h['id'] for h in j.get('hidden') or []] == ['b:analysis'], st)
    store('PUT', '/api/dashboards-hidden', {'scope': 'me', 'keys': []})
    _, j = store('GET', '/api/dashboards')
    rec('外した組み込みを戻せる', 'b:analysis' in [x['id'] for x in j['items']])
    st, s = store('POST', '/api/dashboard-sets', {'name': TAG + 'S', 'scope': 'me', 'body': {'items': ['b:standard', 'b:status']}})
    rec('セットを置ける', st == 201 and s.get('body', {}).get('items') == ['b:standard', 'b:status'], (st, s.get('error')))
    if st == 201:
        store('DELETE', f"/api/dashboard-sets/{s['id']}?base_rev={s['rev']}")


def check_groups():
    path = '/api/masters/equipgroups'
    st, j = store('POST', path, {'name': TAG + 'G', 'set': TAG + 'まとめ', 'equipment': ['テスト設備A']})
    gid = j.get('created')
    rec('設備グループを作れる', st == 201 and gid, (st, j.get('error')))
    if not gid:
        return
    try:
        st, _ = store('POST', path, {'name': TAG + 'G', 'set': TAG + 'まとめ', 'equipment': ['テスト設備B']})
        rec('同じまとめ方に同じ名前は作れない（400）', st == 400, st)
        _, tree = store('GET', '/api/dashboard/equip-tree')
        hit = next((s for s in tree.get('sets') or [] if s['name'] == TAG + 'まとめ'), None)
        rec('スライサーの設備の木にグループが出る', bool(hit) and hit['groups'][0]['members'] == ['テスト設備A'], hit)
        # マスタ管理の画面の約束（§9.82: 直すのは POST /update・id は本文）。決まりは1行に1つの字で直せる
        st, j = store('POST', path + '/update', {'id': gid, 'rulesText': 'テスト設備 で始まる'})
        row = next((x for x in j.get('items') or [] if x['id'] == gid), {})
        rec('決まりを字で直せる（1行に1つ）', st == 200 and row.get('rules') == [{'op': 'prefix', 'value': 'テスト設備'}]
            and row.get('rulesText') == 'テスト設備 で始まる', (st, row.get('rules'), j.get('error')))
        rec('当てはまる設備は決まりの分も（テスト設備A・B）', {'テスト設備A', 'テスト設備B'} <= set(row.get('matched') or []), row.get('matched'))
        st, j = store('POST', path + '/update', {'id': gid, 'rulesText': 'テスト設備'})
        rec('比べ方の無い決まりは断る（400・例を言う）', st == 400 and '例' in (j.get('error') or ''), st)
        st, _ = store('POST', path + '/update', {'id': gid, 'equipment': '*'})
        rec('「すべての設備」はグループに入れない（400）', st == 400, st)
        st, _ = store('POST', path + '/update', {'name': 'x'})
        rec('どのグループか（id）の無い書き込みは断る（400）', st == 400, st)
    finally:
        st, j = store('POST', path + '/delete', {'id': gid})
        rec('設備グループを消せる（POST /delete）', st == 200 and gid not in [x['id'] for x in j.get('items') or []], st)


def check_empty_total():
    """1 行も当たらない数字のパネル: 数える物と合計は 0（前は総計のマスが無く、画面が「–」＝分からないと出した）"""
    p = {'visual': 'kpi', 'source': 'plan', 'body': {'rows': [], 'measures': [{'agg': 'count'}, {'agg': 'distinct', 'column': '設備名'}]},
         'filters': [{'column': '状態', 'op': 'eq', 'value': '無い状態_' + TAG}]}
    st, a = query(p)
    cell = next((c for c in a.get('cells') or [] if not c['r'] and not c['c']), None)
    rec('当たる行が無くても総計は 0（件数・種類）', st == 200 and cell is not None and cell['v'] == [0, 0], (st, a.get('error'), cell))


def check_view_mode():
    if not mode('view'):
        rec('閲覧モードへ切り替えられる（この端末の権限）', False)
        return
    try:
        st, a = query({'visual': 'kpi', 'source': 'rec', 'body': {'measures': [{'agg': 'lots'}]}})
        rec('閲覧モードでも数は読める', st == 200 and 'cells' in a, (st, a.get('error')))
        st2, _ = _mk(TAG + 'V')
        rec('閲覧モードでは保存しない（403）', st2 == 403, st2)
    finally:
        mode('edit')


def main():
    made = []
    try:
        mode('edit')
        check_sources()
        items = check_list()
        check_panels(items)
        check_fields()
        check_save(made)
        check_hidden_and_sets(made)
        check_groups()
        check_empty_total()
        check_view_mode()
    finally:
        for i in made:
            store('DELETE', f'/api/dashboards/{i}')
        store('PUT', '/api/dashboards-hidden', {'scope': 'me', 'keys': []})
    print(f'\n== {sum(R)}/{len(R)} PASS ==')
    sys.exit(0 if all(R) else 1)


if __name__ == '__main__':
    main()
