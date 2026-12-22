# -*- coding: utf-8 -*-
"""操業データ選択肢マスタの書き手（Rust・§9.759）。

書く口はぜんぶ HTTP（Rust の入口）を通す。固定するのは**Python 版（`tests/lib/operation_choice_oracle.py`・凍結した答え）と
同じ操作を流して、答え（成功・断りの文・数）も表の中身も同じになること**:

  1. 登録: 名前・値は前後の空白を落とす・対象設備と親の値は重複を落とす（並びでも文字でも）・並びの既定はまとまりの最大＋10・
     同じ（名前，値）の2行目は作らず今の値を残す・空の名前／値は断る
  2. 更新: IDで直す・送っていない欄は今の値のまま・出さないにしても説明だけ直すと出さないまま
  3. まとまりの改名: 移動先に同じ値が在れば古いほうを消す・参照している項目の選択肢名も追従する
  4. まとまりの削除: 使っている項目があれば断る（409）・無ければ消せる
  5. 並べ替え: 渡した行だけ10刻みで書く（読めないIDは飛ばす）
  6. 使用回数: 在る値だけ数える（手打ちの値で行を作らない）
  7. 削除
  8. 表の用意の口: 空の表を作ると種が入る（Python 版と同じ行）・何度呼んでも同じ
  9. 測定画面の口（`measure`・§9.783）: 元の6マスタの1度だけの移行（読めない表があるあいだは印を立てない・利用者が消した物を
     復活させない）と、欄ごとの選べる値が Python 版と同じ
"""
import os, sys, json, shutil, sqlite3, tempfile, urllib.request, urllib.error
from pathlib import Path

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
sys.path.insert(0, ROOT)
sys.path.insert(0, os.path.join(ROOT, 'tests', 'lib'))
from backend.db_access import connect                      # noqa: E402
import operation_repo_oracle as op      # noqa: E402
import operation_choice_oracle as oc                       # noqa: E402
import operation_item_oracle as oi                         # noqa: E402

B = 'http://127.0.0.1:5029'
R = []


def rec(n, ok, d=''):
    R.append(bool(ok)); print(('PASS' if ok else 'FAIL') + ': ' + n + (' -- ' + str(d)[:300] if d else ''))


def get(path):
    with urllib.request.urlopen(B + path, timeout=30) as r:
        return json.loads(r.read())


def post(path, body):
    req = urllib.request.Request(B + path, data=json.dumps(body, ensure_ascii=False).encode(), headers={'Content-Type': 'application/json'})
    try:
        with urllib.request.urlopen(req, timeout=30) as r:
            return r.getcode(), json.loads(r.read())
    except urllib.error.HTTPError as e:
        try:
            return e.code, json.loads(e.read())
        except Exception:
            return e.code, {}


SFX = str(os.getpid())
G = 'ZC' + SFX              # まとまり名の頭
CH = '/api/operation-choice-master'
master = get('/api/equipment-master')['master_path']
AUDIT = {'登録者ID', '更新者ID', '登録日時', '更新日時', '選択肢ID'}

tmp = connect(Path(tempfile.mkdtemp()) / 'o.sqlite3', False, 'sqlite')
oc.ensure_choice_table(tmp)
oi.ensure_item_table(tmp)                # 項目の表（改名・削除の相手）
rs = connect(Path(master), False)              # 実物のマスタ（項目の行を足す・片付けるだけに使う）
ids = {}                                 # 名前 -> (Rust の行ID, Python 版の行ID)


def rows_of(cn, pred):
    out = []
    for d in oc.CHOICE_DEF.fetch(cn):
        if pred(d['選択肢名']):
            out.append(json.dumps({k: v for k, v in d.items() if k not in AUDIT}, ensure_ascii=False, sort_keys=True, default=str))
    return sorted(out)


def same_tables(label, pred=None, need_rows=True):
    pred = pred or (lambda n: str(n).startswith(G))
    a, b = rows_of(rs, pred), rows_of(tmp, pred)
    rec(label, a == b and (bool(a) or not need_rows), (a[:3], b[:3]) if a != b else len(a))


def py_call(fn):
    try:
        return True, fn()
    except ValueError as e:
        return False, str(e)


def save(label, body, kw, name=None, update=False, expect_ok=None, id_of=None):
    """同じ操作を Rust（HTTP）と Python 版へ流し、成功か断りか・断りの文が同じことを見る。"""
    b = dict(body)
    kw = dict(kw)
    if id_of:
        b['id'] = ids[id_of][0]
        kw['choice_id'] = ids[id_of][1]
    code, r = post(CH + ('/update' if update else ''), b)
    ok_py, v = py_call(lambda: oc.choice_upsert(tmp, b.get('name'), b.get('value'), 'u', **kw))
    ok_rs = code == 200
    same = ok_rs == ok_py and (ok_rs or r.get('error') == v)
    if expect_ok is not None:
        same = same and ok_rs == expect_ok
    if ok_rs and ok_py and name:
        ids[name] = (r.get('id'), v)
    rec(label, same, (code, r, v) if not same else '')
    return r if ok_rs else None


def add_item(group_name, item_name):
    """項目を1つ足して選択肢のまとまりを使わせる（両方の表へ）。"""
    for cn in (rs, tmp):
        oi.item_upsert(cn, 'u', equipment='*', name=item_name, kind='選択', choice=group_name)


def drop_item(item_name):
    for cn in (rs, tmp):
        cn.execute('DELETE FROM [操業データ項目マスタ] WHERE [項目名]=?', [item_name]); cn.commit()


def item_choice(cn, item_name):
    r = cn.execute('SELECT [選択肢名] FROM [操業データ項目マスタ] WHERE [項目名]=?', [item_name]).fetchone()
    return r[0] if r else None


A, Bn, C = G + 'A', G + 'B', G + 'C'
IT = 'ZC項目' + SFX
try:
    post('/api/access-mode', {'mode': 'edit'})
    # ---- 1 登録 ----
    save('登録できる（空白を落とす・対象設備と親の値は重複を落とす）',
         {'name': f' {A} ', 'value': ' 山田 ', 'reading': 'やまだ', 'equipment': 'ラインA,ラインA、ラインB', 'parentValue': ['X', 'X', 'Y'], 'note': 'メモ'},
         dict(reading='やまだ', equipment='ラインA,ラインA、ラインB', parent_value=['X', 'X', 'Y'], note='メモ'), name='a1', expect_ok=True)
    same_tables('登録のあと表の中身が Python 版と同じ')
    save('同じ（名前，値）は2行目を作らず今の値を残す', {'name': A, 'value': '山田', 'note': '直した'}, dict(note='直した'), expect_ok=True)
    same_tables('その結果も同じ（よみ・対象設備・親の値は今のまま）')
    for v in ('鈴木', '佐藤', '高橋'):
        save(f'並びの既定はまとまりの最大＋10（{v}）', {'name': A, 'value': v}, dict(), name='a_' + v, expect_ok=True)
    same_tables('並びの結果も同じ')
    save('「すべての設備」が含まれれば * へ丸める', {'name': A, 'value': '田中', 'equipment': 'ラインA,*'}, dict(equipment='ラインA,*'), expect_ok=True)
    save('空の名前は断る', {'name': '  ', 'value': 'x'}, dict(), expect_ok=False)
    save('空の値は断る', {'name': A, 'value': ' '}, dict(), expect_ok=False)
    save('値が0でも文字として登録できる', {'name': A, 'value': 0}, dict(), expect_ok=True)
    same_tables('その結果も同じ')
    # ---- 2 更新 ----
    save('IDで無効にできる（呼び名）', {'name': A, 'value': '山田', 'enabledText': '無効'}, dict(enabled=False), update=True, id_of='a1', expect_ok=True)
    save('説明だけ直しても出さないままになる', {'name': A, 'value': '山田', 'note': '説明だけ'}, dict(note='説明だけ'), update=True, id_of='a1', expect_ok=True)
    same_tables('更新の結果も同じ（無効のまま・よみ・親の値は残る）')
    save('IDで並びを指定できる', {'name': A, 'value': '山田', 'order': '5'}, dict(order=5), update=True, id_of='a1', expect_ok=True)
    same_tables('並びを指定した結果も同じ')
    code, e = post(CH + '/update', {'name': A, 'value': 'x'})
    rec('更新でIDなしは400', code == 400 and e.get('error') == '更新対象IDがありません。', (code, e))
    # ---- 3 まとまりの改名 ----
    for v in ('P', 'Q', 'R'):
        save(f'改名の元に値を足す（{v}）', {'name': Bn, 'value': v}, dict(), name='b_' + v, expect_ok=True)
    for v in ('Q', 'S'):
        save(f'改名の先に値を足す（{v}）', {'name': C, 'value': v}, dict(), expect_ok=True)
    add_item(Bn, IT)
    code, r = post(CH + '/rename-group', {'from': Bn, 'to': C})
    ok_py, moved = py_call(lambda: oc.choice_rename_group(tmp, Bn, C, 'u'))
    rec('改名: 動かした行数が同じ（移動先に同じ値が在れば古いほうは消える）', code == 200 and ok_py and r.get('moved') == moved == 2, (code, r, moved))
    same_tables('改名のあと表の中身が同じ')
    rec('改名: 参照している項目の選択肢名も追従する（両方）', item_choice(rs, IT) == C and item_choice(tmp, IT) == C, (item_choice(rs, IT), item_choice(tmp, IT)))
    code, r = post(CH + '/rename-group', {'from': C, 'to': C})
    rec('改名: 同じ名前なら何もしない', code == 200 and r.get('moved') == 0, (code, r))
    code, r = post(CH + '/rename-group', {'from': '', 'to': C})
    rec('改名: 空は400', code == 400, (code, r))
    # ---- 4 まとまりの削除 ----
    code, r = post(CH + '/delete-group', {'name': C})
    ok_py, v = py_call(lambda: oc.choice_delete_group(tmp, C, 'u'))
    rec('削除: 使っている項目があれば断る（409・文も同じ）', code == 409 and not ok_py and r.get('error') == v, (code, r, v))
    drop_item(IT)
    code, r = post(CH + '/delete-group', {'name': C})
    ok_py, n = py_call(lambda: oc.choice_delete_group(tmp, C, 'u'))
    rec('削除: 使われていなければ消せる（行数が同じ）', code == 200 and ok_py and r.get('deleted') == n and n > 0, (code, r, n))
    same_tables('削除のあと表の中身が同じ')
    code, r = post(CH + '/delete-group', {'name': ' '})
    rec('削除: 名前なしは400', code == 400, (code, r))
    # ---- 5 並べ替え ----
    a_ids = [ids['a_' + v] for v in ('高橋', '鈴木', '佐藤')]
    code, r = post(CH + '/reorder', {'ids': [a_ids[0][0], 'x', a_ids[1][0], a_ids[2][0]]})
    ok_py, n = py_call(lambda: oc.choice_reorder(tmp, [a_ids[0][1], 'x', a_ids[1][1], a_ids[2][1]], 'u'))
    rec('並べ替え: 書いた行数が同じ（読めないIDは飛ばす）', code == 200 and ok_py and r.get('saved') == n == 3, (code, r, n))
    same_tables('並べ替えのあと表の中身が同じ（10刻み・飛ばしても位置は進む）')
    code, r = post(CH + '/reorder', {'ids': 'x'})
    rec('並べ替え: 並びが無ければ400', code == 400, (code, r))
    # ---- 6 使用回数 ----
    code, r = post(CH + '/used', {'name': A, 'value': '鈴木'})
    ok_py, n = py_call(lambda: oc.choice_used_bump(tmp, A, '鈴木'))
    rec('使用回数: 在る値は数える', code == 200 and r.get('updated') == n == 1, (code, r, n))
    code, r = post(CH + '/used', {'name': A, 'value': '手打ちの値'})
    ok_py, n = py_call(lambda: oc.choice_used_bump(tmp, A, '手打ちの値'))
    rec('使用回数: 手打ちの値は数えず行も作らない', code == 200 and r.get('updated') == n == 0, (code, r, n))
    code, r = post(CH + '/used', {'name': '', 'value': '鈴木'})
    rec('使用回数: 名前が空なら0', code == 200 and r.get('updated') == 0, (code, r))
    same_tables('使用回数のあと表の中身が同じ')
    # ---- 7 削除 ----
    code, r = post(CH + '/delete', {'id': ids['a_佐藤'][0]})
    ok_py, n = py_call(lambda: oc.choice_delete(tmp, ids['a_佐藤'][1], 'u'))
    rec('削除: 1行消せる', code == 200 and ok_py and r.get('deleted') == n == 1, (code, r, n))
    same_tables('消したあと表の中身が同じ')
    code, r = post(CH + '/delete', {})
    rec('削除: IDなしは400', code == 400, (code, r))
    # ---- 8 表の用意の口 ----
    seed_dir = Path(tempfile.mkdtemp())
    seeded = seed_dir / 's.sqlite3'
    sqlite3.connect(seeded).close()
    c1, r1 = post('/__core/operation/choice', {'op': 'ensure', 'path': str(seeded)})
    c2, r2 = post('/__core/operation/choice', {'op': 'ensure', 'path': str(seeded)})
    rec('表の用意の口: 空の表を作り、2度目は作らない', c1 == 200 and c2 == 200 and r1.get('created') is True and r2.get('created') is False, (r1, r2))
    have = [r[1] for r in sqlite3.connect(seeded).execute('PRAGMA table_info([操業データ選択肢マスタ])')]
    want = list(oc.CHOICE_DEF.all_names())
    rec('Rust が作った表の列が Python の定義と同じ（名前と並び）', have == want, (have, want))
    ref = connect(seed_dir / 'ref.sqlite3', False, 'sqlite')
    oc.ensure_choice_table(ref)
    got = connect(seeded, False, 'sqlite')
    pick = lambda cn: sorted((d['選択肢名'], d['値'], d['表示順'], d['有効'], d['登録者ID']) for d in oc.CHOICE_DEF.fetch(cn))
    rec('種の行が Python 版と同じ', pick(got) == pick(ref) and len(pick(got)) == sum(len(v) for _, v in op.CHOICE_SEEDS), (len(pick(got)), len(pick(ref))))
    # ---- 9 測定画面の口（元の6マスタの1度だけの移行・欄ごとの選べる値） ----
    old = seed_dir / 'old.sqlite3'
    with sqlite3.connect(old) as o:
        o.executescript("""
CREATE TABLE [オペレータマスタ]([オペレータID] INTEGER PRIMARY KEY,[氏名] TEXT,[ﾖﾐｶﾞﾅ] TEXT,[表示順] INTEGER,[有効] INTEGER);
INSERT INTO [オペレータマスタ] VALUES(1,'山田','やまだ',20,NULL),(2,' 佐藤 ',NULL,10,-1),(3,'やめた人','',5,0),(4,'  ','',1,-1),(5,'山田','二人目',30,-1);
CREATE TABLE [オペレータ設備マスタ]([割当ID] INTEGER PRIMARY KEY,[オペレータID] INTEGER,[設備名] TEXT);
INSERT INTO [オペレータ設備マスタ]([オペレータID],[設備名]) VALUES(1,'LS4'),(5,'LS3'),(5,'ＬＳ３'),(5,' '),(2,'LS4');
CREATE TABLE [機器マスタ]([機器ID] INTEGER PRIMARY KEY,[機器名] TEXT,[測定区分] TEXT,[表示順] INTEGER,[有効] INTEGER);
INSERT INTO [機器マスタ] VALUES(1,'MIC-1','板厚',10,-1),(2,'mic-1','板厚用',20,-1),(3,'NOGI','板幅 ',5,NULL),(4,'両用','板厚・板幅',1,-1),(5,'古い','板厚',1,0);
CREATE TABLE [内径種別マスタ]([内径ID] INTEGER PRIMARY KEY,[内径種別] TEXT,[表示順] INTEGER,[有効] INTEGER);
INSERT INTO [内径種別マスタ] VALUES(1,'508',10,-1),(2,'406',5,-1);
CREATE TABLE [バリ揃えマスタ]([バリ揃えID] INTEGER PRIMARY KEY,[バリ揃え] TEXT,[表示順] INTEGER,[有効] INTEGER);
INSERT INTO [バリ揃えマスタ] VALUES(1,'上',10,-1),(2,'独自',20,-1);
CREATE TABLE [スプール種別マスタ]([スプールID] INTEGER PRIMARY KEY,[別の名前] TEXT);
""")
    shutil.copy(old, seed_dir / 'old_py.sqlite3')
    py = connect(seed_dir / 'old_py.sqlite3', False, 'sqlite')
    moved_py = oc.migrate_legacy_choice_masters(py)
    fields = lambda cn: (sorted((d['選択肢名'], d['値'], d['表示順'], d['よみ'], d['対象設備'], d['登録者ID']) for d in oc.CHOICE_DEF.fetch(cn)),
                         sorted((d['組み込みキー'], d['選択肢名'] or '') for d in op.ITEM_DEF.fetch(cn) if d['組み込みキー']))
    measure = lambda eq='': post('/__core/operation/choice', {'op': 'measure', 'equipment': eq, 'path': str(old)})
    c3, r3 = measure('LS4')
    rs_db = connect(old, False, 'sqlite')
    rec('移行: 読めない元表（列が違う）があるあいだは印を立てず、在るぶんは写す・Python 版と同じ', c3 == 200 and r3['migrated'] is False
        and moved_py is False and fields(rs_db) == fields(py) and any(x[1] == '独自' for x in fields(py)[0]), (c3, r3.get('error'), fields(rs_db)[0][:4], fields(py)[0][:4]))
    for cn in (rs_db, py):
        cn.executescript('DROP TABLE [スプール種別マスタ]; CREATE TABLE [スプール種別マスタ]([種別名] TEXT,[表示順] INTEGER,[有効] INTEGER);'
                         "INSERT INTO [スプール種別マスタ] VALUES('紙管',1,-1);")
    c5, r5 = measure('LS4')
    rec('移行: 直ったら続きから写して印を立てる・表の中身が Python 版と同じ', oc.migrate_legacy_choice_masters(py) and r5['migrated'] is True
        and fields(rs_db) == fields(py), (r5.get('error'), fields(rs_db)[0][:4], fields(py)[0][:4]))
    want = {k: op.choice_values(py, op.builtin_choice_name(py, k)) for _g, k in op.LEGACY_CHOICE_GROUPS}
    want['operatorForEquipment'] = op.choice_values(py, op.builtin_choice_name(py, 'operator'), equipment='LS4')
    rec('欄ごとの選べる値が Python 版と同じ（オペレータは設備で絞った顔ぶれも）', r5['choices'] == want and want['operatorForEquipment'] != want['operator']
        and all(want.values()), (r5['choices'], want))
    for cn in (rs_db, py):
        cn.execute("DELETE FROM [操業データ選択肢マスタ] WHERE [選択肢名]='オペレータ'"); cn.commit()
    c6, r6 = measure()
    rec('移行は1度だけ（利用者が全部消した選択肢を復活させない）', r6['migrated'] is False and r6['choices']['operator'] == [], r6)
    c4, r4 = post('/__core/operation/choice', {'op': 'zzz', 'path': str(seeded)})
    rec('知らない操作は断る', c4 == 400, (c4, r4))
finally:
    try:
        with sqlite3.connect(master) as c:
            c.execute('DELETE FROM [操業データ選択肢マスタ] WHERE [選択肢名] LIKE ?', [G + '%'])
            c.execute('DELETE FROM [操業データ項目マスタ] WHERE [項目名]=?', [IT])
    except Exception as e:
        print('後片付けに失敗: ' + repr(e))

bad = [i for i, ok in enumerate(R) if not ok]
print(f'\n合計 {len(R)} 件 / 失敗 {len(bad)} 件')
sys.exit(1 if bad else 0)
