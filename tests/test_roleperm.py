#!/usr/bin/env python3
"""test_roleperm.py: 権限区分「設備作業者」とマスタ編集の段（§9.322）。

============================================================
なぜ要るか
------------------------------------------------------------
利用者の指示は4つ。

 A. 権限区分に**設備作業者**を足す。測定の実績登録はできるが、マスタ類は
    表示せず触れない。ただし**測定画面からの間接登録は許す**。
 B. **マスタ編集**（非表示／閲覧のみ／部分的編集可／編集可）を足す。
 C. **権限区分以上の権限は付与できない**（上限＝キャップ）。
 D. 区分の変更は**より上位の人から**だけ。**自分の区分は自分で触れない**。

ここで固定するのは次の9つ。

 1. 区分は4つで、**上下関係と上限を答えるのは`master_repo`の1箇所**
 2. 保存値が上限を超えていても、**効くのは上限まで**（区分を下げたら段も下がる）
 3. マスタ編集の段は「開く／現場のマスタへ書く／管理のマスタへ書く」を言い分ける
 4. **画面の見せ方（列・絞り込み・並べ替え）は段の対象外**——閉じると
    閲覧のみの端末で列幅ひとつ直せなくなる
 5. **測定画面からの間接登録だけは段を素通りする**（利用者の指示）
 6. 網はBlueprintごと（＝新しいマスタを足しても**黙って穴が空かない**）
 7. 区分の変更は上位からだけ／**自分の行は触れない**／管理者が居ないうちは通す
 8. **消すことも区分の変更**——自分の行を消して制限を外す抜け道を塞ぐ
 9. ルートが実際にこの判定を通っている（区分の門は`test_accessmaster.py`が動いているサーバーで見る・§9.787）
10. **表示列の編集**（§9.512・変更不可／自分の分だけ／編集可）。既定は編集可、
    段はマスタ編集と別の軸、帳票の紙（`report:`）には掛けない、ルートが実際に断る
11. **列が欠けた古いマスタでも、読み取り専用で権限を読める**（黙って既定へ倒れない）
============================================================
"""
import json, os, pathlib, sqlite3, sys, urllib.request

ROOT = pathlib.Path(__file__).resolve().parent.parent
sys.path.insert(0, str(ROOT))
sys.path.insert(0, str(ROOT / 'tests' / 'lib'))

os.environ.setdefault('WAVELOG_CORE_URL', 'http://127.0.0.1:5029')   # 書く口（Rust・§9.764）へ届く道（網のサーバーが5029で立っている）
import apppath  # noqa: F401 `program/` を探索先へ（§9.404）
import app as flask_app                                    # noqa: E402
from backend import access_mode as am, db_access           # noqa: E402
from backend.repositories import master_repo as mr         # noqa: E402
from core_ask import ask  # noqa: E402 書いてよいかの判定は製品の Rust（`edit_levels.rs`・`roles.rs`）へ聞く
import access_master_oracle as ao  # noqa: E402（表を作るのは Rust の口へ移した・サーバー不要の網は凍結した Python 版で作る・§9.764）

R = []
def rec(name, ok, detail=''):
    R.append((name, ok, detail))
    print(('PASS' if ok else 'FAIL') + ': ' + name + ((' -- ' + detail) if detail else ''))

client = flask_app.app.test_client()


def role_change(tc, *a):
    """区分を変えてよいか（この端末の権限と、管理者が居るかは実際の表から引く）→ (管理者が居るか, よいか, 理由)"""
    has = ask('edit_levels', 'has_admin_in_rows', [list(r) for r in mr.access_permission_master_rows(tc)])
    ok, why = ask('edit_levels', 'role_change_decide', mr.permission_flags(tc, a[0], a[1]), has, *a)
    return has, ok, why


D, M, U, O = mr.ROLE_DEVELOPER, mr.ROLE_MAINTAINER, mr.ROLE_USER, mr.ROLE_OPERATOR
HIDE, VIEW, PART, FULL = (mr.MASTER_EDIT_HIDDEN, mr.MASTER_EDIT_VIEW,
                          mr.MASTER_EDIT_PARTIAL, mr.MASTER_EDIT_FULL)
PREFIX = 'RT_ROLE_'
_orig = (am.current_login_id, am.current_pc_name, am._permission_flags, am._mode)


def purge():
    """検証で作った行を**物理的に**消す（削除APIは論理削除・§9.121）。

    マスタDBはランナーのフィクスチャ差し替えの対象外で毎回同じものを使うので、
    残すと次の実行の`has_admin_role_row()`が変わって**判定そのものがずれる**。"""
    try:
        conn = sqlite3.connect(db_access.DBS['MASTER']['path'])
        conn.execute("DELETE FROM [アクセス権限マスタ] WHERE [ログインID] LIKE ?", (PREFIX + '%',))
        conn.commit(); conn.close()
    except Exception:
        pass


def post(url, body):
    return client.post(url, json=dict(body, user_id='test'))


try:
    purge()
    am._mode = 'edit'

    # ==== 1. 区分の上下と上限（A・C） ====================================
    rec('① 区分は4つで、設備作業者がいちばん下',
        mr.ROLES == (D, M, U, O) and mr.role_rank(O) < mr.role_rank(U) < mr.role_rank(M) < mr.role_rank(D),
        str(mr.ROLES))
    rec('① 知らない綴り・空欄は一般ユーザー',
        mr.normalize_role('') == U and mr.normalize_role('工長') == U)
    options = ask('edit_levels', 'master_edit_options', O)
    rec('① 設備作業者の上限は「非表示」（マスタ類は出さない）',
        mr.master_edit_cap(O) == HIDE and options == [HIDE],
        f'{mr.master_edit_cap(O)} / {options}')
    rec('① 残る3区分の上限は「編集可」（触っていない端末の見え方を変えない）',
        all(mr.master_edit_cap(r) == FULL for r in (D, M, U)))
    rec('② 保存値が上限を超えても効くのは上限まで',
        mr.master_edit_effective(O, FULL) == HIDE and mr.master_edit_effective(U, PART) == PART,
        f'{mr.master_edit_effective(O, FULL)}')
    rec('② 空欄の保存値は「編集可」（登録の無い端末と同じ）',
        mr.master_edit_effective(U, '') == FULL and mr.MASTER_EDIT_DEFAULT == FULL)

    # ==== 2. 段が何を許すか（B） ========================================
    want = {HIDE: (False, False, False), VIEW: (True, False, False),
            PART: (True, True, False), FULL: (True, True, True)}
    got = {lv: (mr.master_edit_can(lv, 'open'), mr.master_edit_can(lv, 'write', 'field'),
                mr.master_edit_can(lv, 'write', 'admin')) for lv in mr.MASTER_EDIT_LEVELS}
    rec('③ 4段が「開く／現場へ書く／管理へ書く」を言い分ける', got == want, str(got))

    # ==== 3. 書込ガードが見る範囲（B・6） ================================
    ok_field, _ = mr.master_write_check(U, PART, 'masters', 'masters.operation_item_register')
    ng_admin, why = mr.master_write_check(U, PART, 'masters', 'masters.access_permission_master_update')
    rec('③ 部分的編集可は現場のマスタだけ書ける', ok_field and not ng_admin, why[:40])
    rec('③ 共通設定・データ接続・掃除・生データは管理のマスタ',
        all(mr.master_write_scope(bp, bp + '.x') == 'admin'
            for bp in ('path_config', 'master_tables', 'cleanup', 'rne')))
    exempt = ['masters.column_layout_master_save', 'masters.display_rule_master_save',
              'masters.filter_preset_register', 'masters.sort_preset_register',
              'masters.list_view_master_save', 'masters.schedule_content_master_save']
    rec('④ 画面の見せ方は段の対象外（閲覧のみでも列は直せる）',
        all(mr.master_write_check(U, VIEW, 'masters', e)[0] for e in exempt))
    rec('⑤ 測定画面からの間接登録だけは段を素通りする',
        mr.master_write_check(O, HIDE, 'masters', 'masters.operation_choice_register')[0]
        and not mr.master_write_check(O, HIDE, 'masters', 'masters.operation_choice_delete')[0])
    rec('⑥ 網はBlueprintごと（知らないマスタも既定で塞がる）',
        not mr.master_write_check(U, VIEW, 'masters', 'masters.this_endpoint_does_not_exist')[0])
    rec('⑥ マスタ以外のBlueprintには掛からない（測定・作業予定）',
        mr.master_write_check(O, HIDE, 'measurement', 'measurement.backup')[0]
        and mr.master_write_check(O, HIDE, 'schedule', 'schedule.plan_add')[0])
    rec('① 設備作業者でも測定画面からの間接登録は許される',
        mr.role_can(O, 'choice:inline-add'))
    rec('① 設備作業者には接続状況を出さない',
        not mr.role_can(O, 'presence:view') and all(mr.role_can(r, 'presence:view') for r in (D, M, U)))

    # ==== 4. 上限を超える付与は断る（C） ==================================
    ok, why = ask('edit_levels', 'master_edit_check', O, FULL)
    rec('⑦ 設備作業者に「編集可」は与えられない（理由を書く）',
        (not ok) and '上限' in why, why[:50])
    rec('⑦ 上限までなら通る', ask('edit_levels', 'master_edit_check', O, HIDE)[0] and ask('edit_levels', 'master_edit_check', U, FULL)[0])

    # ==== 5. 誰が区分を変えられるか（D） ==================================
    rec('⑦ 与えられるのは自分より下位だけ（同格は不可）',
        mr.role_can(U, 'role:grant', O) and not mr.role_can(U, 'role:grant', U)
        and not mr.role_can(M, 'role:grant', M) and mr.role_can(M, 'role:grant', U))
    rec('⑦ 開発者だけは制限なし（開発者の行を誰も直せない行き止まりを作らない）',
        mr.role_can(D, 'role:grant', D))
    rec('⑦ 設備作業者は誰の区分も変えられない',
        not any(mr.role_can(O, 'role:grant', r) for r in mr.ROLES))

    # ==== 6. 「最初の1人」の道（D） ======================================
    # **空のマスタで見ること**——本番のマスタには既に開発者が居ることがあり、
    # そこで見ても「管理者が居ないうちは通す」の道を一度も通らない。
    import tempfile
    tdb = pathlib.Path(tempfile.mkdtemp(prefix='wl-roleperm-')) / 'm.sqlite3'
    with db_access.connect(tdb, False) as tc:
        ao.ensure_access_permission_table(tc)
        has, ok, why = role_change(tc, 'nobody', 'PC-X', U, D, None, 'someone', 'PC-Y')
        rec('⑦ 管理者が1人も居なければ、最初の開発者を作れる', ok and not has, why)
        tc.execute("INSERT INTO [アクセス権限マスタ] ([ログインID],[PC名],[編集可否],[有効],[権限区分]) VALUES ('boss','PC-BOSS',1,-1,?)", [D])
        tc.commit()
        has, ok, why = role_change(tc, 'nobody', 'PC-X', U, D, None, 'someone', 'PC-Y')
        rec('⑦ 管理者が1人でも居れば、その道は閉じる', has and not ok, why[:40])

    # ==== 7. 書込ガードが実際に段を見ているか（9） ========================
    def flags(role, level):
        return dict(canEdit=True, canSchedule=False, canFieldReorder=False,
                    fieldReorderEquipment='', role=role, masterEdit=level,
                    masterEditStored=level, matchedId=None)

    am._permission_flags = lambda: flags(O, FULL)   # 設備作業者＝保存値によらず非表示
    # 書込ガードは今も Flask に残る書き口で見る（設備マスタの書き口は Rust へ移った・§9.754。
    # 操業データ項目の書き口も Rust へ移った・§9.761／§9.762 ので、クエリ結合の口で見る）
    r = post('/api/query-join-master', {'name': PREFIX + 'IT'})
    rec('⑨ 設備作業者はマスタへ書けない（書込ガードが断る）',
        r.status_code == 403 and 'マスタは変更できません' in str((r.get_json() or {}).get('error')),
        f'{r.status_code} {str(r.get_json())[:80]}')
    ok, why = mr.master_write_check(O, FULL, 'masters', 'masters.column_layout_master_save')
    rec('④ 見せ方（列レイアウト）は設備作業者でも保存できる', ok, str(why))

    am._permission_flags = lambda: flags(U, FULL)
    r = post('/api/query-join-master', {'name': PREFIX + 'IT'})
    rec('⑨ 編集可なら書込ガードは通す（触っていない端末を巻き添えにしない）',
        r.status_code != 403, f'{r.status_code} {str(r.get_json())[:70]}')

    # ==== 8. 列が足りない古いマスタでも読める ============================
    with db_access.connect(tdb, False) as c:
        cid = c.execute("INSERT INTO [アクセス権限マスタ] ([ログインID],[PC名],[編集可否],[有効],[権限区分],[マスタ編集]) VALUES (?,'PC-C',1,-1,?,?)",
                        [PREFIX + 'C', U, PART]).lastrowid
        c.commit()
        f = mr.permission_flags(c, PREFIX + 'C', 'PC-C')
    rec('② 効いている段と、どの行が効いているかを返す',
        f['masterEdit'] == PART and f['role'] == U and f['matchedId'] == cid, str(f))

    # **読み取り専用の接続で、後の版で足した列が無いマスタ**（利用者の報告「開発者
    # 権限なのに、スケジュールモードへの切り替えができなくなりました」）。権限は
    # 読み取り専用で引くのに、以前は読むたびに列を足しにいき、1列でも無いと
    # 「読み取り専用」で投げて**黙って既定（スケジュール不可・一般ユーザー）**へ
    # 倒れていた。上の節は書込の接続・列のそろったマスタしか見ておらず素通りした。
    READ = ('スケジュール可否', '現場段取り可否', '現場段取り対象設備', '権限区分', 'マスタ編集', '表示列編集')
    tdir = pathlib.Path(tempfile.mkdtemp(prefix='wl-permcols-'))
    bad = []
    for miss in (None,) + READ:
        odb = tdir / f'm{READ.index(miss) if miss else "_"}.sqlite3'
        have = [n for n in READ if n != miss]
        oc = sqlite3.connect(odb)
        oc.execute('CREATE TABLE [アクセス権限マスタ] ([権限ID] INTEGER PRIMARY KEY AUTOINCREMENT,'
                   '[ログインID] TEXT,[PC名] TEXT,[編集可否] INTEGER,[表示順] INTEGER,[有効] INTEGER,'
                   '[登録者ID] TEXT,[更新者ID] TEXT,[登録日時] DATETIME,[更新日時] DATETIME'
                   + ''.join(f',[{n}] TEXT' for n in have) + ')')
        val = {'スケジュール可否': 1, '現場段取り可否': 0, '現場段取り対象設備': '',
               '権限区分': D, 'マスタ編集': FULL, '表示列編集': mr.COLUMN_EDIT_FULL}
        oc.execute('INSERT INTO [アクセス権限マスタ] ([ログインID],[PC名],[編集可否],[表示順],[有効]'
                   + ''.join(f',[{n}]' for n in have) + ') VALUES (?,?,1,10,-1' + ',?' * len(have) + ')',
                   ['old', 'PC-OLD'] + [val[n] for n in have])
        oc.commit(); oc.close()
        want = {'canSchedule': 'スケジュール可否' in have, 'role': D if '権限区分' in have else mr.ROLE_DEFAULT}
        try:
            with db_access.connect(odb, True) as c:
                got = mr.permission_flags(c, 'old', 'PC-OLD')
            got = {k: got[k] for k in want}
        except Exception as e:
            got = f'{type(e).__name__}: {e}'
        if got != want:
            bad.append(f'{miss or "欠けなし"}→{got}')
    rec('⑪ 列が1つ欠けたマスタでも、読み取り専用で権限を読める（無い列だけが既定）',
        not bad, ' / '.join(bad)[:200])
    # 読む側は列を足さない（§9.764）。足すのは書く側（Rust・試験表`access_master`の`ensure`が見る）
    m5 = tdir / 'old10.sqlite3'
    oc = sqlite3.connect(m5)
    oc.execute('CREATE TABLE [アクセス権限マスタ] ([権限ID] INTEGER PRIMARY KEY AUTOINCREMENT,[ログインID] TEXT,[PC名] TEXT,[編集可否] INTEGER,'
               '[表示順] INTEGER,[有効] INTEGER,[登録者ID] TEXT,[更新者ID] TEXT,[登録日時] DATETIME,[更新日時] DATETIME)')
    oc.commit(); oc.close()
    with db_access.connect(m5, False) as c:
        mr.access_permission_master_rows(c)
        not_by_reader = '表示列編集' not in db_access.cols(c, mr.ACCESS_PERMISSION_TABLE)
    rec('⑪ 読む側は列を足さない', not_by_reader, str(not_by_reader))
    am._permission_flags = _orig[2]
    j = client.get('/api/access-mode').get_json() or {}
    rec('⑪ 権限を読めていれば permissionError は空（倒れた理由だけを運ぶ）',
        j.get('permissionError') == '', str(j.get('permissionError'))[:80])

    # ==== 10. 表示列の編集（§9.512） ===================================
    CN, CS, CF = mr.COLUMN_EDIT_NONE, mr.COLUMN_EDIT_SELF, mr.COLUMN_EDIT_FULL
    rec('⑩ 表示列の編集は3段で、既定（空欄・知らない綴り）は編集可',
        mr.COLUMN_EDIT_LEVELS == (CN, CS, CF) and mr.normalize_column_edit('') == CF
        and mr.normalize_column_edit('?') == CF, str(mr.COLUMN_EDIT_LEVELS))
    rec('⑩ 段が許すこと: 変更不可＝何も／自分の分だけ＝自分の分／編集可＝みんなの分も',
        [(mr.column_edit_can(l, 'own'), mr.column_edit_can(l, 'common')) for l in (CN, CS, CF)]
        == [(False, False), (True, False), (True, True)])
    rec('⑩ 帳票の紙（report:）には段を掛けない（同じマスタに住むが表示列ではない）',
        ask('edit_levels', 'column_edit_check', CN, '', 'report:A')[0] is True
        and ask('edit_levels', 'column_edit_check', CN, '', 'list:A:B')[0] is False)
    rec('⑩ 登録の無い端末の既定は編集可（今までの見え方を変えない）',
        mr._DEFAULT_PERMISSION_FLAGS['columnEdit'] == CF and am._FALLBACK_FLAGS['columnEdit'] == CF)
    T = 'list:RT:CE'

    # 段の判定の組合せは Rust の試験（`column_layout::tests`・試験表`list_read`）が見張る。ここは**動いている入口が、
    # マスタに置いたこの端末の段を読んで答える**こと（つなぎ）を、この端末の行の段を実際に変えて見る（§9.780）
    (am.current_login_id, am.current_pc_name) = _orig[:2]
    here = _orig[2]().get('matchedId')

    def set_level(level):
        conn = sqlite3.connect(db_access.DBS['MASTER']['path'])
        conn.execute('UPDATE [アクセス権限マスタ] SET [表示列編集]=? WHERE [権限ID]=?', (level, here)); conn.commit(); conn.close()

    def can(target):
        with urllib.request.urlopen('http://127.0.0.1:5029/api/column-layout-master?user=test&target=' + target, timeout=30) as r:
            g = json.loads(r.read())
        return g.get('columnEdit'), g.get('canEditOwnColumns'), g.get('canEditCommonColumns')
    was = sqlite3.connect(db_access.DBS['MASTER']['path']).execute('SELECT [表示列編集] FROM [アクセス権限マスタ] WHERE [権限ID]=?', (here,)).fetchone()
    rec('⑩ 前提: この端末の行がマスタに在る', was is not None, str(here))
    try:
        set_level(CN); none = can(T); paper = can('report:RT_CE')
        set_level(CS); own = can(T)
    finally:
        set_level(was[0] if was else None)
    rec('⑩ 読むときに「何を保存してよいか」を返す（画面は受け取るだけ）', none == (CN, False, False), str(none))
    rec('⑩ 自分の分だけの端末は、自分の分だけ保存できると返る', own == (CS, True, False), str(own))
    rec('⑩ 帳票の紙（report:）は段を掛けない（読むときも編集可と返る）', paper[1:] == (True, True), str(paper))
    for url in ('/api/column-layout-master', '/api/column-layout-master/scope', '/api/schedule-column-master'):
        r = client.post(url, json={'target': T, 'widths': {'A': 80}, 'user_id': 'test'})
        rec('⑩ 書く口は Rust が答える（Flask に口は無い）: ' + url, r.status_code in (404, 405), f'{r.status_code}')
    rec('⑩ 書く口の名前が Rust の担当に載っている',
        all('masters.' + n in am._SERVED_BY_RUST for n in ('column_layout_master_save', 'column_layout_master_scope', 'schedule_column_master_save')))

finally:
    try:
        conn = sqlite3.connect(db_access.DBS['MASTER']['path'])
        conn.execute("DELETE FROM [列レイアウトマスタ] WHERE [対象] IN ('list:RT:CE','report:RT_CE')")
        conn.execute("DELETE FROM [列レイアウト個人設定マスタ] WHERE [対象]='list:RT:CE'")
        conn.commit(); conn.close()
    except Exception as e:
        print('後片付けに失敗: ' + str(e))
    purge()
    try:
        conn = sqlite3.connect(db_access.DBS['MASTER']['path'])
        conn.execute("DELETE FROM [設備マスタ] WHERE [設備名] LIKE ?", (PREFIX + '%',))
        conn.execute("DELETE FROM [列レイアウトマスタ] WHERE [対象]='list:RT:RT'")
        conn.commit(); conn.close()
    except Exception:
        pass
    (am.current_login_id, am.current_pc_name, am._permission_flags, am._mode) = _orig

ng = [n for n, ok, _ in R if not ok]
print(f'\n{len(R) - len(ng)}/{len(R)} PASS')
sys.exit(1 if ng else 0)
