#!/usr/bin/env python3
"""test_xlsxexport.py: 一覧の Excel 出力 `POST /api/table/export-xlsx`（Rust の `xlsx.rs`・§9.660）。

答えの字（シートの XML・書式・保存名の見出し）が Python と同じかは試験表 `xlsxexport`（凍結・`test_parity`）が見る。
ここで見るのは**実際に動いている入口を通した**ときの3つ:
 1. 出来たファイルが本物の `.xlsx` として読める（zip の検査値・Python の読み手 `xlsx_io.read_sheet()` で値が戻る）
 2. 閲覧・スケジュールモードの端末でも出せる（読むだけの操作＝書込の関門に掛けない。Python は 403 で断っていた）
 3. 壊れた本文は 400 の `{error, kind}` で断る（500 や HTML の 400 にしない）
"""
import json
import pathlib
import sys
import urllib.error
import urllib.request
import zipfile
import io

ROOT = pathlib.Path(__file__).resolve().parent.parent
sys.path[:0] = [str(ROOT), str(ROOT / 'tests' / 'lib')]

import xlsx_io  # noqa: E402 パスを通してから読む（試験の側の読み手・§9.782）

B = 'http://127.0.0.1:5029'
R = []


def rec(name, ok, detail=''):
    R.append(bool(ok))
    print(('PASS' if ok else 'FAIL') + ': ' + name + ((' -- ' + str(detail)) if detail else ''))


def post(path, body, raw=None):
    data = raw if raw is not None else json.dumps(body).encode('utf-8')
    req = urllib.request.Request(B + path, data=data, method='POST', headers={'Content-Type': 'application/json'})
    try:
        with urllib.request.urlopen(req, timeout=60) as r:
            return r.status, dict(r.headers), r.read()
    except urllib.error.HTTPError as e:
        return e.code, dict(e.headers), e.read()


def mode(m):
    s, _, _ = post('/api/access-mode', {'mode': m})
    return s


BODY = {'name': '仕掛 一覧', 'sheet': '仕掛', 'header': ['ロット', '板厚', '備考'],
        'rows': [['L007', 1.5, 'a&b'], ['L008', 12, ''], ['007', None, '改\n行']], 'widths': [12, 8, 20]}
try:
    mode('edit')
    st, hd, data = post('/api/table/export-xlsx', BODY)
    rec('1: 200 で .xlsx を返す', st == 200 and hd.get('Content-Type', '').endswith('spreadsheetml.sheet'), f'{st} {hd.get("Content-Type")}')
    cd = hd.get('Content-Disposition', '')
    rec('1: 保存名は日本語の名前＋時刻（filename* で渡る）', cd.startswith('attachment; filename=') and "filename*=UTF-8''%E4%BB%95%E6%8E%9B%20%E4%B8%80%E8%A6%A7_" in cd and cd.endswith('.xlsx'), cd)
    rec('1: 履歴を残さない見出し（Cache-Control: no-store）', 'no-store' in hd.get('Cache-Control', ''), hd.get('Cache-Control'))
    z = zipfile.ZipFile(io.BytesIO(data))
    rec('1: zip の検査値が全部合う', z.testzip() is None and len(z.namelist()) == 6, str(z.namelist()))
    got = xlsx_io.read_sheet(data)
    rec('1: 読み戻すとシート名・見出し・値が同じ（先頭ゼロの字は字のまま・数は数）',
        got['sheet'] == '仕掛' and got['rows'][0] == ['ロット', '板厚', '備考']
        and got['rows'][1][0] == 'L007' and got['rows'][1][1] == '1.5' and got['rows'][1][2] == 'a&b'
        and got['rows'][3][0] == '007', json.dumps(got, ensure_ascii=False)[:200])

    # 2) モードで断らない
    for m in ('view', 'schedule'):
        mode(m)
        st2, _, d2 = post('/api/table/export-xlsx', BODY)
        rec(f'2: {m}モードの端末でも出せる（読むだけの操作）', st2 == 200 and d2[:2] == b'PK', st2)
    mode('edit')

    # 3) 壊れた本文は 400（JSON）
    for label, raw in (('JSON でない', b'{bad'), ('オブジェクトでない', b'[1]'), ('空の本文', b'')):
        s3, h3, d3 = post('/api/table/export-xlsx', None, raw=raw)
        j = {}
        try:
            j = json.loads(d3)
        except ValueError:
            pass
        rec(f'3: {label}は 400 の {{error, kind}} で断る', s3 == 400 and j.get('error') and j.get('kind'), f'{s3} {d3[:80]}')
    s4, _, d4 = post('/api/table/export-xlsx', {'header': ['a'] * 16385})
    rec('3: 列が多すぎる（16385）は 400 で理由を言う', s4 == 400 and '16385列' in (json.loads(d4).get('error') or ''), d4[:80])
finally:
    mode('edit')

print(f'== {sum(R)}/{len(R)} PASS ==')
sys.exit(0 if all(R) else 1)
