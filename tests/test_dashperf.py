#!/usr/bin/env python3
"""test_dashperf.py: ダッシュボードの数え方の速さ（利用者の指示・§9.631 ③）。

============================================================
利用者の指示
------------------------------------------------------------
「ダッシュボード計算処理が非常に遅いです。データの取得元確認と処理の高速化も検討してください。」

物差し（評価関数）:
 1. 既定のダッシュボード（`BUILTIN_DEFAULT`）の全パネルを1回ずつ問い合わせたときの、材料（測定データ・作業予定）を
    作り直した回数。材料が変わっていなければ、1回の表示で作るのは元ごとに**1回まで**（前はパネルの数だけ作っていた）
 2. 2回目の表示（材料が変わっていない）で作り直す回数は 0
 3. 1回目・2回目の合計時間（数字は記録だけ。機械で違うので固定しない）
 4. 速くしても答えは同じ（1回目と2回目のパネルの答えが同じ）
 5. 材料が変わったら作り直す（測定データを1件足すと、本日の作業ロットが1つ増える）
**自分が作った記録だけ**を片付ける（finally）。
============================================================
"""
import json
import pathlib
import sys
import time
import os
import urllib.request
os.environ.setdefault('WAVELOG_CORE_URL', 'http://127.0.0.1:5029')   # 予定の読みが共有の予定の口（Rust・網が立てる入口）を呼ぶ（§9.732）
from datetime import datetime, timedelta

ROOT = pathlib.Path(__file__).resolve().parent.parent
sys.path.insert(0, str(ROOT))

from backend import core_call  # noqa: E402 パスを通してから読む

R = []
TAG = 'DASHPERF'


def rec(name, ok, detail=''):
    R.append(bool(ok))
    print(('PASS' if ok else 'FAIL') + ': ' + name + ((' -- ' + str(detail)) if detail else ''))


def post(path, body):
    """画面と同じ口へ → (状態コード, 本文の字)"""
    st, _h, raw = core_call.call('POST', path, body=json.dumps(body, ensure_ascii=False).encode('utf-8'), headers={'Content-Type': 'application/json'})
    return st, raw.decode('utf-8', 'replace')


def made():
    """写しを作った回数（起動してから・元ごと）。聞くだけで、材料が変わっていれば作り直しも起きる"""
    ask = lambda k: json.loads(core_call.call('POST', '/__core/dashboard/material', body=json.dumps({'kind': k}).encode(), headers={'Content-Type': 'application/json'})[2])
    return {k: ask(k)['made'] for k in ('rec', 'plan')}


def counted(before):
    now = made()
    return {k: now[k] - before[k] for k in now}


def home_panels():
    """★標準が無いときに開く組み込みのパネル（中身は Rust が持つ・§9.795）"""
    b = json.loads((ROOT / 'desktop/core/src/dash_builtins.json').read_text(encoding='utf-8'))
    return next(x for x in b['layouts'] if 'b:' + x['key'] == b['default'])['body']['panels']


def show_once():
    """既定のダッシュボードを1回描く（パネルごとに1回の問い合わせ）→ (合計ミリ秒, {id: 答え}, {id: ミリ秒})"""
    out, ms = {}, {}
    t0 = time.perf_counter()
    for p in home_panels():
        t = time.perf_counter()
        st, _h, raw = core_call.call('POST', '/api/dashboard/query', body=json.dumps({'panel': p}, ensure_ascii=False).encode('utf-8'),
                                     headers={'Content-Type': 'application/json'})
        ms[p['id']] = round((time.perf_counter() - t) * 1000)
        j = json.loads(raw.decode('utf-8') or 'null') or {}
        j.pop('now', None)
        j.pop('timing', None)
        out[p['id']] = (st, json.dumps(j, ensure_ascii=False, sort_keys=True, default=str))
    return round((time.perf_counter() - t0) * 1000), out, ms


def main():
    rid = f'{TAG}-{int(time.time())}'
    try:
        # 表の用意（最初の読み取りで1回だけ書く・マスタが変わるので正しく作り直す）を済ませてから、材料が変わらないあいだを測る
        urllib.request.urlopen(os.environ['WAVELOG_CORE_URL'] + '/api/report-block-master', timeout=30).read()
        c0 = made()
        n_rec_panels = sum(1 for p in home_panels() if p.get('source') == 'rec')
        n_plan_panels = sum(1 for p in home_panels() if p.get('source') == 'plan')
        t1, a1, ms1 = show_once()
        c1 = counted(c0)
        rec(f'1回目: 測定データを作るのは1回まで（{c1["rec"]}回・パネル {n_rec_panels}枚）', c1['rec'] <= 1, ms1)
        rec(f'1回目: 作業予定を作るのは1回まで（{c1["plan"]}回・パネル {n_plan_panels}枚）', c1['plan'] <= 1)
        print(f'INFO: 1回目の合計 {t1}ms')
        c0 = made()
        t2, a2, ms2 = show_once()
        c2 = counted(c0)
        rec(f'2回目（材料が同じ）: 作り直さない（測定データ {c2["rec"]}回・作業予定 {c2["plan"]}回。分をまたげば予定だけ1回）', c2['rec'] == 0 and c2['plan'] <= 1, ms2)
        print(f'INFO: 2回目の合計 {t2}ms')
        # 作業予定の数（経過・いままでの棒）は「いま」で動く。分をまたいだ回は、予定のパネルを比べない
        moving = {p['id'] for p in home_panels() if p.get('source') == 'plan'} if c2['plan'] else set()
        diff = [k for k in a1 if k not in moving and a1[k] != a2.get(k)]
        rec('速くしても答えは同じ（1回目と2回目）', not diff, diff)
        rec('5xx を返したパネルは 0', all(v[0] < 500 for v in a2.values()), {k: v[0] for k, v in a2.items()})
        # 材料が変わったら作り直す: 本日の記録を1件足すと本日の作業ロットが1つ増える
        iso = (datetime.now() - timedelta(minutes=1)).replace(microsecond=0).astimezone().isoformat()
        payload = json.dumps({'id': rid, 'status': '完了', 'updatedAt': iso, 'basic': {'lotNo': rid},
                              'settings': {'registeredEquipment': 'テスト設備A'},
                              'workTime': {'startAt': iso, 'endAt': iso}, 'measurements': {}})
        code, text = post('/api/measurement/backup', {'id': rid, 'lotNo': rid, 'inspectionNo': '', 'equipment': 'テスト設備A', 'status': '完了',
                                                      'codec': 'json-full-v32', 'payload': payload, 'user_id': 'test', 'updated_at_iso': iso})
        rec('記録を1件足せる', code == 200, text[:200])
        _t3, a3, _ms3 = show_once()
        c3 = counted(c0)
        rec(f'材料が変わったら作り直す（測定データ {c3["rec"]}回・本日の作業ロットの答えが変わる）',
            c3['rec'] == 1 and a3['todayLots'] != a2['todayLots'], (a2['todayLots'][1][:160], a3['todayLots'][1][:160]))
    finally:
        try:
            post('/api/measurement/backup/delete', {'id': rid})
        except Exception as e:  # noqa: BLE001 片付けに失敗しても結果は出す
            print('INFO: 片付けに失敗', e)
    print(f'合計: {sum(R)}/{len(R)} PASS')
    return 0 if all(R) else 1


if __name__ == '__main__':
    sys.exit(main())
