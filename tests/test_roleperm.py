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

 1. 区分は4つで、**上下関係と上限を答えるのは Rust の`roles.rs`・`edit_levels.rs`**（全部の組合せは試験表が見る）
 2. 保存値が上限を超えていても、**効くのは上限まで**（区分を下げたら段も下がる）
 3. マスタ編集の段は「開く／現場のマスタへ書く／管理のマスタへ書く」を言い分ける
 4. **画面の見せ方（列・絞り込み・並べ替え）は段の対象外**——閉じると
    閲覧のみの端末で列幅ひとつ直せなくなる
 5. **測定画面からの間接登録だけは段を素通りする**（利用者の指示）
 6. 網はBlueprintごと（＝新しいマスタを足しても**黙って穴が空かない**）
 7. 区分の変更は上位からだけ／**自分の行は触れない**／管理者が居ないうちは通す
 8. **消すことも区分の変更**——自分の行を消して制限を外す抜け道を塞ぐ
 9. ルートが実際にこの判定を通っている（一時の置き場に立てたアプリの、この端末の行を変えて見る）
10. **表示列の編集**（§9.512・変更不可／自分の分だけ／編集可）。既定は編集可、
    段はマスタ編集と別の軸、帳票の紙（`report:`）には掛けない、ルートが実際に断る
11. **列が欠けた古いマスタでも、読み取り専用で権限を読める**（黙って既定へ倒れない）
============================================================
"""
import pathlib, shutil, sys, tempfile

ROOT = pathlib.Path(__file__).resolve().parent.parent
sys.path.insert(0, str(ROOT / 'tests' / 'lib'))
from core_ask import ask  # noqa: E402 判定は製品の Rust（`roles.rs`・`edit_levels.rs`・`access_repo.rs`）へ聞く
from own_app import App  # noqa: E402

R = []
def rec(name, ok, detail=''):
    R.append((name, ok, detail))
    print(('PASS' if ok else 'FAIL') + ': ' + name + ((' -- ' + str(detail)[:200]) if detail else ''))


D, M, U, O = '開発者', 'メンテナンス者', '一般ユーザー', '設備作業者'
HIDE, VIEW, PART, FULL = '非表示', '閲覧のみ', '部分的編集可', '編集可'
CN, CS, CF = '変更不可', '自分の分だけ', '編集可'
E = lambda fn, *a: ask('edit_levels', fn, *a)
can = lambda *a: ask('roles', 'role_can', *a)
check = lambda role, level, ep: E('master_write_check', role, level, ep.split('.')[0], ep)

# ==== 1. 区分の上下と上限（A・C） ====================================
rank = lambda r: ask('roles', 'role_rank', r)
rec('① 区分は4つで、設備作業者がいちばん下', rank(O) < rank(U) < rank(M) < rank(D))
rec('① 知らない綴り・空欄は一般ユーザー', [ask('roles', 'normalize_role', v) for v in ('', '工長')] == [U, U])
options = E('master_edit_options', O)
rec('① 設備作業者の上限は「非表示」（マスタ類は出さない）', E('master_edit_cap', O) == HIDE and options == [HIDE], options)
rec('① 残る3区分の上限は「編集可」（触っていない端末の見え方を変えない）', all(E('master_edit_cap', r) == FULL for r in (D, M, U)))
rec('② 保存値が上限を超えても効くのは上限まで', E('master_edit_effective', O, FULL) == HIDE and E('master_edit_effective', U, PART) == PART)
rec('② 空欄の保存値は「編集可」（登録の無い端末と同じ）', E('master_edit_effective', U, '') == FULL)

# ==== 2. 段が何を許すか（B） ========================================
want = {HIDE: [False, False, False], VIEW: [True, False, False], PART: [True, True, False], FULL: [True, True, True]}
got = {lv: [E('master_edit_can', lv, 'open', 'field'), E('master_edit_can', lv, 'write', 'field'), E('master_edit_can', lv, 'write', 'admin')] for lv in want}
rec('③ 4段が「開く／現場へ書く／管理へ書く」を言い分ける', got == want, got)

# ==== 3. 書込の門が見る範囲（B・6） ================================
no = check(U, PART, 'masters.access_permission_master_update')
rec('③ 部分的編集可は現場のマスタだけ書ける', check(U, PART, 'masters.operation_item_register')[0] and not no[0], no[1])
rec('③ 共通設定・データ接続・掃除・生データは管理のマスタ',
    all(E('master_write_scope', bp, bp + '.x') == 'admin' for bp in ('path_config', 'master_tables', 'cleanup', 'rne')))
exempt = ['column_layout_master_save', 'display_rule_master_save', 'filter_preset_register', 'sort_preset_register', 'list_view_master_save',
          'schedule_content_master_save']
rec('④ 画面の見せ方は段の対象外（閲覧のみでも列は直せる）', all(check(U, VIEW, 'masters.' + e)[0] for e in exempt))
rec('⑤ 測定画面からの間接登録だけは段を素通りする',
    check(O, HIDE, 'masters.operation_choice_register')[0] and not check(O, HIDE, 'masters.operation_choice_delete')[0])
rec('⑥ 門は Blueprint ごと（知らないマスタも既定で塞がる）', not check(U, VIEW, 'masters.this_endpoint_does_not_exist')[0])
rec('⑥ マスタ以外には掛からない（測定・作業予定）', check(O, HIDE, 'measurement.backup')[0] and check(O, HIDE, 'schedule.plan_add')[0])
rec('① 設備作業者でも測定画面からの間接登録は許される', can(O, 'choice:inline-add', ''))
rec('① 設備作業者には接続状況を出さない', not can(O, 'presence:view', '') and all(can(r, 'presence:view', '') for r in (D, M, U)))

# ==== 4. 上限を超える付与は断る（C） ==================================
ok, why = E('master_edit_check', O, FULL)
rec('⑦ 設備作業者に「編集可」は与えられない（理由を書く）', (not ok) and '上限' in why, why)
rec('⑦ 上限までなら通る', E('master_edit_check', O, HIDE)[0] and E('master_edit_check', U, FULL)[0])

# ==== 5. 誰が区分を変えられるか（D） ==================================
rec('⑦ 与えられるのは自分より下位だけ（同格は不可）',
    can(U, 'role:grant', O) and not can(U, 'role:grant', U) and not can(M, 'role:grant', M) and can(M, 'role:grant', U))
rec('⑦ 開発者だけは制限なし（開発者の行を誰も直せない行き止まりを作らない）', can(D, 'role:grant', D))
rec('⑦ 設備作業者は誰の区分も変えられない', not any(can(O, 'role:grant', r) for r in (D, M, U, O)))

# ==== 6. 「最初の1人」の道（D） ======================================
flags_none = E('default_permission_flags')
def grant(rows):
    has = E('has_admin_in_rows', rows)
    return has, E('role_change_decide', flags_none, has, 'nobody', 'PC-X', U, D, None, 'someone', 'PC-Y')
has, (ok, why) = grant([])
rec('⑦ 管理者が1人も居なければ、最初の開発者を作れる', ok and not has, why)
boss = [1, 'boss', 'PC-BOSS', 1, 1, -1, '', '', 0, 0, '', D, '', '']
has, (ok, why) = grant([boss])
rec('⑦ 管理者が1人でも居れば、その道は閉じる', has and not ok, why)

# ==== 8. 列が足りない古いマスタでも読める ============================
# **読み取り専用の接続で、後の版で足した列が無いマスタ**（利用者の報告「開発者権限なのに、スケジュールモードへの切り替えが
# できなくなりました」）。1列でも無いと投げて**黙って既定（スケジュール不可・一般ユーザー）**へ倒れていた。
BASE = ['ログインID', 'PC名', '編集可否', '表示順', '有効', '更新日時', '更新者ID']
LATER = {'スケジュール可否': 1, '現場段取り可否': 0, '現場段取り対象設備': '', '権限区分': D, 'マスタ編集': FULL, '表示列編集': CF}
bad = []
for miss in [None] + list(LATER):
    have = [k for k in LATER if k != miss]
    ddl = 'CREATE TABLE [アクセス権限マスタ] ([権限ID] INTEGER PRIMARY KEY AUTOINCREMENT,' + ','.join(f'[{c}]' for c in BASE + have) + ')'
    f = ask('access_repo', 'permission_flags', ddl, BASE + have, [['old', 'PC-OLD', 1, 10, -1, '', ''] + [LATER[k] for k in have]], 'old', 'PC-OLD')
    want = {'canSchedule': miss != 'スケジュール可否', 'role': U if miss == '権限区分' else D}
    if {k: f.get(k) for k in want} != want:
        bad.append((miss or '欠けなし', f))
rec('⑪ 列が1つ欠けたマスタでも、読み取り専用で権限を読める（無い列だけが既定）', not bad, bad)

# ==== 10. 表示列の編集（§9.512） ===================================
rec('⑩ 既定（空欄・知らない綴り）は編集可', [E('normalize_column_edit', v) for v in ('', '?')] == [CF, CF])
rec('⑩ 段が許すこと: 変更不可＝何も／自分の分だけ＝自分の分／編集可＝みんなの分も',
    [[E('column_edit_can', l, 'own'), E('column_edit_can', l, 'common')] for l in (CN, CS, CF)] == [[False, False], [True, False], [True, True]])
rec('⑩ 帳票の紙（report:）には段を掛けない（同じマスタに住むが表示列ではない）',
    E('column_edit_check', CN, '', 'report:A')[0] is True and E('column_edit_check', CN, '', 'list:A:B')[0] is False)
rec('⑩ 登録の無い端末の既定は編集可（今までの見え方を変えない）', flags_none['columnEdit'] == CF and flags_none['canEdit'] is True)

# ==== 9. 動いているアプリが、この端末の行を読んで答える ==================
tmp = pathlib.Path(tempfile.mkdtemp(prefix='wl-roleperm-'))
app = App(tmp / 'a', {'pc_name': 'PC-A'})
try:
    s, j = app.call('/api/access-mode')
    rec('登録の無い端末は編集モードで始まる', s == 200 and (j['mode'], j['canEdit'], j['canSchedule'], j['role']) == ('edit', True, False, U), j)
    rec('⑪ 権限を読めていれば permissionError は空（倒れた理由だけを運ぶ）', j['permissionError'] == '', j['permissionError'])
    rec('名乗りと、その出どころを答える', (j['pcName'], j['pcNameSource']) == ('PC-A', '設定（共通設定のPC名）') and bool(j['loginId']), (j['loginId'], j['pcNameSource']))
    s, j = app.call('/api/access-mode', {'mode': 'schedule'})
    rec('権限の無いモードへは切り替えられない（403）', s == 403 and '権限がありません' in j['error'], j)
    rec('知らないモードは400', [app.call('/api/access-mode', b)[0] for b in ({}, {'mode': 'x'}, {'mode': None})] == [400] * 3)

    write = lambda: app.call('/api/equipment-master', {'name': 'RT_設備', 'user_id': 't'})
    col = lambda t: app.call('/api/column-layout-master?user=t&target=' + t)[1]
    save = lambda who: app.call('/api/column-layout-master', {'target': 'list:RT:CE', 'widths': {'A': 80}, 'user_id': who})
    app.row(権限区分=O, マスタ編集=FULL)
    j = app.call('/api/access-mode')[1]
    rec('⑨ 設備作業者は、保存値が「編集可」でもマスタを開けない', (j['masterEdit'], j['canOpenMaster']) == (HIDE, False), j['masterEdit'])
    s, j = write()
    rec('⑨ 設備作業者はマスタへ書けない（門が断る）', s == 403 and 'マスタは変更できません' in j['error'], j)
    rec('④ 見せ方（列レイアウト）は設備作業者でも保存できる', save('t')[0] == 200)
    app.row(権限区分=U)
    s, j = write()
    rec('⑨ 編集可なら門は通す（触っていない端末を巻き添えにしない）', s == 200, j)

    app.row(表示列編集=CN)
    none, paper = col('list:RT:CE'), col('report:RT_CE')
    s, j = save('t')
    app.row(表示列編集=CS)
    own = col('list:RT:CE')
    three = lambda g: (g['columnEdit'], g['canEditOwnColumns'], g['canEditCommonColumns'])
    rec('⑩ 読むときに「何を保存してよいか」を返す（画面は受け取るだけ）', three(none) == (CN, False, False), three(none))
    rec('⑩ 変更不可の端末の保存は断る', s == 403, j)
    rec('⑩ 自分の分だけの端末は、自分の分だけ保存できると返る', three(own) == (CS, True, False), three(own))
    rec('⑩ 帳票の紙（report:）は段を掛けない（読むときも編集可と返る）', three(paper)[1:] == (True, True), three(paper))

    app.row(編集可否=0, スケジュール可否=1)
    app.restart()
    j = app.call('/api/access-mode')[1]
    rec('編集不可・スケジュール可の端末は、スケジュールモードで始まる', (j['mode'], j['canEdit']) == ('schedule', False), j['mode'])
    app.row(スケジュール可否=0)
    app.restart()
    rec('どちらも不可の端末は、閲覧モードで始まる', app.call('/api/access-mode')[1]['mode'] == 'view')
finally:
    app.close()
    shutil.rmtree(tmp, ignore_errors=True)

ng = [n for n, ok, _ in R if not ok]
print(f'\n{len(R) - len(ng)}/{len(R)} PASS')
sys.exit(1 if ng else 0)
