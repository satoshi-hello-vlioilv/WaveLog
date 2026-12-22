#!/usr/bin/env python3
"""test_cleanup.py: 不要ファイルの掃除（§9.249・§9.789）を、画面と同じ口で実物の置き場に対して確かめる。

判定（何を残すか・世代・日数・若い一時ファイル）は Rust の試験表`cleanup`と`cleanup.rs`の単体の試験が見る。
ここは「消す道具」が**口のところで**守ること:
 1. 種別の並びと、画面が使う形が返る。置き場は実在の場所を指す
 2. 下見（`dryRun`）は消さない。押すと、置いた古い書きかけだけが消えて、隣の若い物・残す物は残る
 3. 綴り違い・知らない種別・形の違う指定は**消す前に**断る（黙って「全部」と読まない）
 4. 閲覧・スケジュールモードの端末からは消せない（見るのはできる）
 5. 決まり（日数・世代）は保存した値がその場で効く。本物のデータは1件も減らない
"""
import json
import os
import pathlib
import sys
import time
import urllib.error
import urllib.request

ROOT = pathlib.Path(__file__).resolve().parent.parent
sys.path.insert(0, str(ROOT))

from backend import paths  # noqa: E402

B = os.environ.get('WAVELOG_CORE_URL', 'http://127.0.0.1:5029')
KEYS = ['mirror', 'tmp', 'logs', 'rneBackup', 'pending', 'work', 'runtime', 'pycache']
R = []


def rec(name, ok, detail=''):
    R.append((name, ok, detail))
    print(('PASS' if ok else 'FAIL') + ': ' + name + ((' -- ' + str(detail)[:300]) if detail else ''))


def call(path, body=None):
    req = urllib.request.Request(B + path, headers={'Content-Type': 'application/json'},
                                 data=None if body is None else json.dumps(body, ensure_ascii=False).encode())
    try:
        with urllib.request.urlopen(req, timeout=60) as r:
            return r.status, json.loads(r.read())
    except urllib.error.HTTPError as e:
        return e.code, json.loads(e.read() or b'{}')



box = paths.runtime_dir()
tag = f'wl-cleanup-{os.getpid()}'
old, young, stay = box / f'{tag}-old.tmp', box / f'{tag}-young.tmp', box / f'{tag}-stay.json'
master = pathlib.Path(paths.master_db_file())
mode0 = call('/api/access-mode')[1].get('mode')
saved = None
try:
    call('/api/access-mode', {'mode': 'edit'})
    for p in (old, young, stay):
        p.write_text('x', encoding='utf-8')
    t = time.time() - 2 * 86400
    for p in (old, stay):
        os.utime(p, (t, t))

    st, d = call('/api/cleanup')
    rec('種別の並びは決まった8つ', st == 200 and [c['key'] for c in d['categories']] == KEYS, [c.get('key') for c in d.get('categories', [])])
    rec('画面が使う形（合計・決まり・状態・置き場）を持つ', {'total', 'policy', 'state', 'places'} <= set(d)
        and d['total']['files'] == sum(c['files'] for c in d['categories']), sorted(d))
    rec('置き場はこのアプリの実在の場所', pathlib.Path(d['places']['logs']) == paths.logs_dir()
        and pathlib.Path(d['places']['work']) == paths.work_dir(), d['places'])
    names = {e['name'] for c in d['categories'] for e in c['examples']}
    rec('本物のデータの名前が、消える物の例に出てこない', not names & {master.name, 'records.sqlite3', 'schedule.sqlite3'}, names)

    st, dry = call('/api/cleanup/run', {'categories': ['runtime'], 'dryRun': True})
    rec('下見は数えるだけで消さない', st == 200 and dry['dryRun'] is True and dry['removed'] >= 1 and old.exists(), dry)
    bad = [call('/api/cleanup/run', b) for b in ({'categories': ['runtime'], 'dryrun': True}, {'categories': 'runtime'},
                                                {'categories': ['runtime', 'nai']})]
    rec('綴り違い・形の違う指定・知らない種別は、消す前に断る', all(s == 400 and x.get('error') for s, x in bad) and old.exists(), bad)

    denied = {}
    for m in ('view', 'schedule'):
        call('/api/access-mode', {'mode': m})
        denied[m] = (call('/api/cleanup/run', {'categories': ['runtime']})[0], call('/api/cleanup')[0])
    call('/api/access-mode', {'mode': 'edit'})
    rec('閲覧・スケジュールモードでは消せない（見るのはできる）', all(v == (403, 200) for v in denied.values()) and old.exists(), denied)

    size = master.stat().st_size
    st, got = call('/api/cleanup/run', {'categories': ['runtime']})
    rec('押すと、古い書きかけだけが消える', st == 200 and got['removed'] == dry['removed'] and not old.exists()
        and young.exists() and stay.exists(), got)
    after = call('/api/cleanup')[1]
    rec('最後の掃除の結果が、続けて読んだ答えに出る', after['state']['lastRemoved'] == got['removed']
        and abs((after['state']['lastRunAt'] or 0) - time.time()) < 60, after['state'])
    rec('マスタは減っていない', master.stat().st_size == size, (size, master.stat().st_size))

    saved = {k: v for k, v in (call('/api/path-config-master')[1].get('values') or {}).items() if k.startswith('cleanup_')}
    st, x = call('/api/path-config-master', {'cleanup_keep_days': '9', 'cleanup_keep_generations': '2', 'user_id': 'test'})
    pol = call('/api/cleanup')[1]['policy']
    rec('保存した決まりは、その場で効く', st == 200 and (pol['keepDays'], pol['keepGenerations']) == (9, 2), (st, x if st != 200 else '', pol))
except Exception as e:
    rec('途中で止まりました', False, repr(e))
finally:
    if saved is not None:
        call('/api/path-config-master', {**{'cleanup_keep_days': '', 'cleanup_keep_generations': ''},
                                         **{k: v for k, v in saved.items() if k in ('cleanup_keep_days', 'cleanup_keep_generations')},
                                         'user_id': 'test'})
    for p in (old, young, stay):
        p.unlink(missing_ok=True)
    if mode0:
        call('/api/access-mode', {'mode': mode0})

ng = [x for x in R if not x[1]]
print('\n=== SUMMARY ===')
print(f'{len(R)-len(ng)}/{len(R)} passed')
for n, _, dd in ng:
    print(f' - {n} {dd}')
sys.exit(1 if ng else 0)
