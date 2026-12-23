#!/usr/bin/env python3
"""test_eqstd.py: 設備ごとの「1ロットあたり標準時間」（§9.114）。

============================================================
なぜ要るか
------------------------------------------------------------
スケジュールの見積は実績から作る換算係数モデル（`desktop/core/src/load_factor.rs`）が
出す。だが**実績が1件も無い立ち上げ時**はモデルが組めず、全設備一律の
暫定既定値（120分）になっていた。設備によって1ロットの所要はまるで違うので、
そのままでは最初のスケジュールが使い物にならない。

そこで設備マスタへ「1ロットあたり標準時間（分）」を持たせ、**実績が無い
ときだけ**それを使う。実績がたまればモデルが優先される（この値は初期の
保険であって、実績を上書きするものではない）。

ここで固定するのは5つ。
 1. 保存できる（登録・編集・空欄に戻す）
 2. 空欄は「未設定」であって0分ではない（0・負・文字は未設定として扱う）
 3. **実績が無いときの見積がその値になる**（source='equipment-standard'）
 4. 未設定なら従来どおりの暫定既定値（source='default'）
 5. **実績があるときはモデルが優先**される（標準時間で上書きされない）
============================================================
"""
import pathlib
import sys

ROOT = pathlib.Path(__file__).resolve().parent.parent
sys.path[:0] = [str(ROOT), str(ROOT / 'tests' / 'lib')]

import apppath  # noqa: F401 `program/` を探索先へ（§9.404）
import app as flask_app                                   # noqa: E402
from core_ask import ask  # noqa: E402

R = []
def rec(name, ok, detail=''):
    R.append((name, ok, detail))
    print(('PASS' if ok else 'FAIL') + ': ' + name + ((' -- ' + detail) if detail else ''))

client = flask_app.app.test_client()


def core_get(path):
    """テーブル生データ（素の表）は Rust の入口が答える（§9.778）。"""
    import json as _j
    import urllib.parse as _p
    import urllib.request as _u
    with _u.urlopen('http://127.0.0.1:5029' + _p.quote(path, safe='/?=&'), timeout=30) as r:
        return _j.loads(r.read())


def core_post(path, body):
    """設備マスタの登録・更新は Rust の入口が受ける（§9.754）。読む・消すは Flask のクライアントのまま。"""
    import json as _j
    import urllib.request as _u
    import urllib.parse as _p
    req = _u.Request('http://127.0.0.1:5029' + _p.quote(path), data=_j.dumps(body, ensure_ascii=False).encode(), headers={'Content-Type': 'application/json'})
    try:
        with _u.urlopen(req, timeout=30) as r:
            return _j.loads(r.read())
    except Exception as e:
        return {'error': repr(e)}


core_post('/api/access-mode', {'mode': 'edit'})
# **実行ごとに一意にする**（tests/README.md）。設備の削除は論理削除なので、
# 同じ名前で登録し直すと「過去に削除された設備と同じ名前です」で409になり、
# 2回目以降の実行が最初の1件目から落ちる（実際に落ちた）。
PREFIX = '標準時間テスト設備'
NAME = PREFIX + str(int(__import__('time').time() * 1000))[-7:]


SNAP = set()


def snapshot():
    """触る前の行（rowid）を控える（§9.362 ⑤）。

    製品の「設備を削除」は**論理削除**（`有効=0`）なので、APIで消しても
    **行は残る**。名前で拾うと同じ名前を使う他の網と食い違う（§9.284）ので、
    「**触る前に居なかった行**」だけを消せるようにここで控える。
    """
    global SNAP
    try:
        r = core_get('/api/master-table/設備マスタ?limit=2000')
        SNAP = {it['id'] for it in (r.get('items') or [])}
    except Exception as e:
        print('  [snapshot]', e)


def cleanup():
    """作った設備は必ず消す（残すと後続の俯瞰ボード・設備リストの件数が変わる）。"""
    try:
        r = core_get('/api/equipment-master') or {}
        for it in (r.get('items') or []):
            if str(it.get('name') or '').startswith(PREFIX):
                client.post('/api/equipment-master/delete',
                            json={'id': it['id'], 'force': True, 'user_id': 'tests'})
    except Exception as e:
        print('  [cleanup]', e)
    # 論理削除で残った行を素の表から片付ける。
    try:
        if SNAP:
            r = core_get('/api/master-table/設備マスタ?limit=2000')
            for it in (r.get('items') or []):
                if it['id'] not in SNAP:
                    core_post('/api/master-table/設備マスタ/delete', {'id': it['id']})
    except Exception as e:
        print('  [cleanup] 増えた行を消せませんでした:', e)


def main():
    try:
        cleanup()
        snapshot()

        # ---- 2) 登録・取得・編集・空欄へ戻す ----
        r = core_post('/api/equipment-master', {'name': NAME, 'standardMinutes': 45, 'user_id': 'tests'})
        rec('標準時間を付けて設備を登録できる', bool(r.get('ok')), str(r)[:120])

        def find():
            items = (core_get('/api/equipment-master') or {}).get('items') or []
            return next((x for x in items if x.get('name') == NAME), None)

        it = find()
        rec('登録した標準時間が一覧に返る', bool(it) and it.get('standardMinutes') == 45.0,
            str(it and it.get('standardMinutes')))

        core_post('/api/equipment-master/update', {'id': it['id'], 'name': NAME, 'standardMinutes': 75, 'user_id': 'tests'})
        it = find()
        rec('編集で標準時間を変えられる', bool(it) and it.get('standardMinutes') == 75.0,
            str(it and it.get('standardMinutes')))

        core_post('/api/equipment-master/update', {'id': it['id'], 'name': NAME, 'standardMinutes': '', 'user_id': 'tests'})
        it = find()
        rec('空欄に戻すと未設定になる（0分にならない）',
            bool(it) and it.get('standardMinutes') == '', repr(it and it.get('standardMinutes')))

        # ---- 1) 正規化: 0・負・文字は「未設定」・大きすぎる値は上限で止める（丸1日を超える入力は打ち間違い） ----
        def saved(v):
            r = core_post('/api/equipment-master/update', {'id': it['id'], 'name': NAME, 'standardMinutes': v, 'user_id': 'tests'})
            return (find() or {}).get('standardMinutes') if r.get('ok') else r

        bad = [f'{v!r}→{got!r}(期待{w!r})' for v, w in (('0', ''), ('-5', ''), ('あ', ''), ('30', 30.0), ('45.5', 45.5), (90, 90.0))
               if (got := saved(v)) != w]
        rec('0・負・文字は未設定として扱う', not bad, ' / '.join(bad))
        rec('現実的でない大きさは上限（1440分）で止める', saved('99999') == 1440, str(saved('99999')))

        # ---- 3〜5) 予定の見積（製品の Rust に聞く。材料は設備マスタの1行と実績のモデル） ----
        #   ① その設備自身の実績モデル(equipment)
        #   ② 設備マスタの標準時間(equipment-standard)
        #   ③ 全設備をまとめたモデル(pooled)
        #   ④ 全体の暫定既定値(default)
        def model(basis, t0):
            return {'T0': t0, 'factors': {}, 'counts': {}, 'boundaries': {}, 'sigmaLog': 0.0, 'basis': basis, 'n': 25, 'equipment': NAME}

        def estimate(standard, m=None, name=NAME):
            row = {'kind': '作業', 'title': 'L0001', 'estimateMinutes': None, 'detail': {}}
            e = ask('plan_estimate', 'resolve', [], [[NAME, -1, standard]], [], name, m, [row])[0]
            return e['minutes'], e['source']

        for name, got, want in (
                ('実績が無ければ設備の標準時間を使う', estimate(33), (33.0, 'equipment-standard')),
                ('標準時間が未設定なら暫定既定値のまま', estimate(None), (120, 'default')),
                # 上書きすると、実績が集まっても精度が上がらない
                ('その設備自身の実績モデルは標準時間より優先される', estimate(33, model('equipment', 200.0)), (200.0, 'model')),
                # pooled は設備ごとの差をならした値。逆にすると、他設備の実績がある現場ではこの設定が一度も効かない
                ('全設備をまとめたモデルより設備の標準時間が優先される', estimate(33, model('pooled', 500.0)), (33.0, 'equipment-standard')),
                ('標準時間が未設定ならまとめたモデルをそのまま使う', estimate(None, model('pooled', 500.0)), (500.0, 'model')),
                ('知らない設備名・空の設備名でも暫定既定値で済む', (estimate(33, name='存在しない設備XYZ'), estimate(33, name='')),
                 ((120, 'default'), (120, 'default')))):
            rec(name, got == want, f'{got}（期待 {want}）')
    finally:
        cleanup()

    ng = [x for x in R if not x[1]]
    print(f'\n== {len(R) - len(ng)}/{len(R)} PASS ==')
    sys.exit(1 if ng else 0)


main()
