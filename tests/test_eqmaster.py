# -*- coding: utf-8 -*-
"""設備マスタの書き手（Rust・§9.754）。書く口はぜんぶ HTTP（Rust の入口）を通す。

固定すること:
 1. 登録: 値が整って入る（最大条数は1〜40・標準時間は0.1分刻み・使わない機能は語彙の並び・旧い入力内容の綴りは読み替え・運用モードは鍵）
 2. 同じ名前（全角・大文字小文字のゆれも）は新しい行を作らず「登録済み」と答える
 3. 入力内容を全部外す・名前が空は400
 4. 更新: IDが無いは400・送らない鍵は今の値のまま・別の設備の名前に変えるのは409
 5. 改名すると、設備名を字で持つ内部マスタ（アクセス権限の現場段取り対象設備）も追従する
 6. 削除は無効化（行は残る）・同じ名前の登録は選択を求め（409）、復元と「別の設備として登録」ができる・退避した名前へ参照が追従する
 7. 口（運用モードの書き込み・知らない設備と字は400）
"""
import os, sys, json, sqlite3, urllib.request, urllib.error

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
sys.path.insert(0, ROOT)
B = 'http://127.0.0.1:5029'
R = []


def rec(n, ok, d=''):
    R.append(bool(ok)); print(('PASS' if ok else 'FAIL') + ': ' + n + (' -- ' + str(d) if d else ''))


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


def items():
    return get('/api/equipment-master')['items']


def item(name):
    return next((i for i in items() if i['name'] == name), None)


SFX = str(os.getpid())
N1, N2 = 'ZE設備' + SFX, 'ZE別' + SFX
master = get('/api/equipment-master')['master_path']
made_access = []
try:
    post('/api/access-mode', {'mode': 'edit'})
    before = len(items())
    # ---- 1 ----
    code, a = post('/api/equipment-master', {'name': N1, 'kind': ' 板 ', 'maxStrips': 99, 'standardMinutes': 2.25, 'maxLineSpeed': '120.55',
                                              'disabledFeatures': 'report、measure,zzz', 'disabledMeasureItems': '母材,丈毎', 'runMode': '厳密'})
    i1 = item(N1) or {}
    rec('登録: 200・新規', code == 200 and a.get('registered') is True and a.get('name') == N1, (code, a))
    rec('登録: 最大条数99→40・区分・標準時間2.25→2.2・速度', (i1.get('maxStrips'), i1.get('kind'), i1.get('standardMinutes'), i1.get('maxLineSpeed')) == (40, '板', round(2.25, 1), round(120.55, 1)), i1)
    rec('登録: 使わない機能は語彙の並び・旧い入力内容の綴りは読み替え・運用モードは鍵',
        i1.get('disabledFeatures') == ['measure', 'report'] and i1.get('disabledMeasureItems') == ['全長', '寸法・外観'] and i1.get('runMode') == 'strict', i1)
    # ---- 2 ----
    n = len(items())
    code, b = post('/api/equipment-master', {'name': N1.lower()})
    rec('同じ名前（ゆれも）は新しい行を作らず登録済みと答える', code == 200 and b.get('registered') is False and b.get('reused') is True and len(items()) == n, (code, b))
    # ---- 3 ----
    code, e = post('/api/equipment-master', {'name': N2, 'disabledMeasureItems': '全長,寸法・外観,板厚・板幅,ラテラルボー,バリ,テレスコープ,巻ずれ,フラットネス'})
    rec('入力内容を全部外すのは400', code == 400 and '入力内容をすべて外すことはできません' in e.get('error', '') and item(N2) is None, (code, e))
    code, e = post('/api/equipment-master', {'name': '  '})
    rec('名前が空は400', code == 400 and e.get('error') == '設備名を入力してください。', (code, e))
    # ---- 4 ----
    code, e = post('/api/equipment-master/update', {'name': N1})
    rec('IDが無いは400', code == 400 and e.get('error') == '更新対象IDがありません。', (code, e))
    code, c2 = post('/api/equipment-master', {'name': N2})
    code, u = post('/api/equipment-master/update', {'id': i1['id'], 'name': N1, 'maxStrips': '', 'kind': 'コイル'})
    i1b = item(N1) or {}
    rec('更新: 送らない鍵（機能・入力内容・運用モード）は今の値のまま・空欄の条数は未設定',
        code == 200 and i1b.get('disabledFeatures') == ['measure', 'report'] and i1b.get('runMode') == 'strict' and i1b.get('maxStrips') == ''
        and i1b.get('kind') == 'コイル' and u.get('renamedReferences') == 0, (code, u, i1b))
    code, u = post('/api/equipment-master/update', {'id': i1['id'], 'name': N2.upper()})
    rec('別の設備の名前（ゆれも）に変えるのは409', code == 409 and N2 in u.get('error', ''), (code, u))
    # ---- 5 ----
    NEW = N1 + '改'
    with sqlite3.connect(master) as c:
        for who, eq in (('zea' + SFX, N1), ('zeb' + SFX, 'LS3,' + N1.lower()), ('zec' + SFX, '*'), ('zed' + SFX, 'ほかの設備')):
            c.execute('INSERT INTO [アクセス権限マスタ] ([ログインID],[PC名],[現場段取り対象設備]) VALUES (?,?,?)', [who, 'zepc' + SFX, eq])
            made_access.append(who)
    code, u = post('/api/equipment-master/update', {'id': i1['id'], 'name': NEW})
    with sqlite3.connect(master) as c:
        got = {r[0]: r[1] for r in c.execute('SELECT [ログインID],[現場段取り対象設備] FROM [アクセス権限マスタ] WHERE [PC名]=?', ['zepc' + SFX])}
    rec('改名: 対象設備（1つ・カンマ区切りの中の1つ）が追従し、*と別の設備は触らない・件数を返す',
        code == 200 and got.get('zea' + SFX) == NEW and got.get('zeb' + SFX) == 'LS3,' + NEW and got.get('zec' + SFX) == '*'
        and got.get('zed' + SFX) == 'ほかの設備' and u.get('renamedReferences') == 2, (code, u, got))
    # ---- 6 ----
    # 消す前の確かめ（予定・停止・換算係数の件数は試験表`access_master`の`refs`）。現場段取りの対象は「A,B」の列挙でも数える
    with sqlite3.connect(master) as c:
        c.execute("INSERT INTO [アクセス権限マスタ] ([ログインID],[PC名],[編集可否],[有効],[現場段取り可否],[現場段取り対象設備]) VALUES (?,?,1,1,1,?)",
                  ['zelist' + SFX, 'zepc' + SFX, '別の設備、' + NEW])
    code, d = post('/api/equipment-master/delete', {'id': i1['id']})
    with sqlite3.connect(master) as c:
        c.execute('DELETE FROM [アクセス権限マスタ] WHERE [ログインID]=?', ['zelist' + SFX])
    rec('使っているデータがあれば、消さずに内訳を返す（409）', code == 409 and d.get('code') == 'schedule_references_exist'
        and d['references']['fieldReorderTerminals'] >= 1 and set(d['references']) == {'pendingPlans', 'inProgressPlans', 'completedPlans', 'calendarRows',
                                                                                      'stopReasonRows', 'loadFactorOverrideRows', 'fieldReorderTerminals'}
        and item(NEW) is not None, (code, d))
    code, d = post('/api/equipment-master/delete', {})
    rec('IDの無い削除は400', code == 400 and 'ID' in d.get('error', ''), (code, d))
    code, d = post('/api/equipment-master/delete', {'id': i1['id'], 'force': True})
    rec('削除は無効化（一覧から消える・行は残る）', code == 200 and item(NEW) is None, (code, d))
    code, e = post('/api/equipment-master', {'name': NEW})
    rec('削除済みの同名の登録は選択を求める（409）', code == 409 and e.get('code') == 'inactive_equipment_name_conflict' and e.get('existingId') == i1['id'], (code, e))
    code, r = post('/api/equipment-master', {'name': NEW, 'reuseExisting': True})
    rec('復元: 同じ行が有効に戻る', code == 200 and r.get('reused') is True and (item(NEW) or {}).get('id') == i1['id'], (code, r))
    post('/api/equipment-master/delete', {'id': i1['id'], 'force': True})
    code, r = post('/api/equipment-master', {'name': NEW, 'reuseExisting': False})
    retired = r.get('retiredAs', '')
    with sqlite3.connect(master) as c:
        got = {x[0]: x[1] for x in c.execute('SELECT [ログインID],[現場段取り対象設備] FROM [アクセス権限マスタ] WHERE [PC名]=?', ['zepc' + SFX])}
    rec('別の設備として登録: 古い行は退避名へ・参照も退避名へ・新しい行が有効',
        code == 200 and r.get('registered') is True and retired.startswith(NEW + '(旧') and (item(NEW) or {}).get('id') != i1['id']
        and got.get('zea' + SFX) == retired and r.get('retiredReferences') == 2, (code, r, got))
    # ---- 7 ----
    code, m = post('/__core/equipment/op', {'op': 'run_mode', 'equipment': N2, 'mode': 'strict', 'uid': 't'})
    rec('口: 運用モードを書く', code == 200 and m.get('count') == 1 and (item(N2) or {}).get('runMode') == 'strict', (code, m))
    code, m = post('/__core/equipment/op', {'op': 'run_mode', 'equipment': '無い設備' + SFX, 'mode': 'strict'})
    rec('口: 知らない設備は400', code == 400 and '設備マスタに' in m.get('error', ''), (code, m))
    code, m = post('/__core/equipment/op', {'op': 'run_mode', 'equipment': N2, 'mode': '厳しい'})
    rec('口: 語彙に無い字は400', code == 400 and '運用モードは' in m.get('error', ''), (code, m))
finally:
    # 試験で作った行を後片付け（無効化では行が残るので、素の SQL で消す）
    try:
        with sqlite3.connect(master) as c:
            c.execute('DELETE FROM [設備マスタ] WHERE [設備名] LIKE ?', ['ZE%' + SFX + '%'])
            c.execute('DELETE FROM [アクセス権限マスタ] WHERE [PC名]=?', ['zepc' + SFX])
    except Exception as e:
        print('後片付けに失敗: ' + repr(e))

bad = [i for i, ok in enumerate(R) if not ok]
print(f'\n合計 {len(R)} 件 / 失敗 {len(bad)} 件')
sys.exit(1 if bad else 0)
