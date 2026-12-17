# -*- coding: utf-8 -*-
"""tests/make_fixture.py: 検証用フィクスチャを既知の状態へ作り直す。

    python3 tests/make_fixture.py          # 作業予定を種データへ戻す
    python3 tests/make_fixture.py --show   # 今の中身を表示するだけ

なぜ要るか
----------
テストは共有スケジュールDB(db/test_fixture/share/schedule.sqlite3)へ
作業予定を追加する。後始末を入れる前の実行が残した分が積み上がり、
実測で1003件まで増えていた。増えると:

  * 予定の描画・実績突合が遅くなり、固定待ちのテストが時間切れで落ちる
    (実際にtest_cols/test_split_layout/test_histdelが落ちた)
  * 「先頭の予定行」を見るテストが、どの行を掴むか実行ごとに変わる
    (test_content_applyが落ちた)

安全網が実行のたびに変わるのでは安全網にならないので、既知の状態へ
戻せるようにする。仕掛(SIKALOTNOW)・品質(SIKALOTDEF)は読み取り専用で
テストが書き換えないため作り直さない。
"""
from __future__ import annotations
import os
import sqlite3
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
# 既定はgitが持つ原本。ランナーは原本を汚さないよう作業用コピーを作り、
# その置き場所を WAVELOG_FIXTURE_SHARE で渡してくる。
SHARE = Path(os.environ.get('WAVELOG_FIXTURE_SHARE')
             or ROOT / 'db' / 'test_fixture' / 'share' / 'schedule.sqlite3')
NOW = ROOT / 'db' / 'test_fixture' / 'sikalotnow_test.sqlite3'

# 種データの量。テストが必要とする最低限より少し多めに置く:
#  - 並べ替え・一括追加・分割表示の各テストが複数行を前提にする
#  - 作業可否フラグの検証で「可」と「不可」の両方が要る
SEED_A = 40   # テスト設備A(主役。ほとんどのテストがこの設備を見る)
SEED_B = 6    # テスト設備B(俯瞰ボードで2設備以上あることの確認用)
# **テスト設備Bの予定に入れるロット（仕掛の41〜46本目）は、仕掛でも設計設備がテスト設備B**（§9.637）。
# 予定へ入れる口が設計設備を確かめるので、ほかの設備のロットを種にすると「入るはずのない予定」になる
# （前はテスト設備Aのロットを種にしていた）。仕掛のフィクスチャ（sikalotnow_test.sqlite3）はそう直してある。


def show(conn: sqlite3.Connection) -> None:
    for (name,) in conn.execute(
            "SELECT name FROM sqlite_master WHERE type='table' ORDER BY name"):
        n = conn.execute(f'SELECT COUNT(*) FROM "{name}"').fetchone()[0]
        print(f'  {name}: {n}件')
    print('  -- 作業予定の設備別 --')
    for eq, n in conn.execute(
            'SELECT 設備名,COUNT(*) FROM 作業予定 GROUP BY 設備名 ORDER BY 設備名'):
        print(f'     {eq}: {n}')


def lots(limit: int, offset: int = 0):
    """仕掛フィクスチャから、残仕掛設備ｺｰｽ付きのロットを順に取る。
    実データと同じ形(detailに残仕掛設備ｺｰｽを持つ)で予定を作るため。"""
    with sqlite3.connect(f'file:{NOW}?mode=ro', uri=True) as c:
        c.row_factory = sqlite3.Row
        return [dict(r) for r in c.execute(
            'SELECT * FROM 仕掛 ORDER BY ロット番号 LIMIT ? OFFSET ?', [limit, offset])]


def seed(conn: sqlite3.Connection) -> None:
    import json
    conn.execute('DELETE FROM 作業予定')
    conn.execute("DELETE FROM sqlite_sequence WHERE name='作業予定'")
    order = 0
    for equipment, count, offset in (('テスト設備A', SEED_A, 0),
                                     ('テスト設備B', SEED_B, SEED_A)):
        for row in lots(count, offset):
            order += 1
            # 画面から投入したときと同じ形にする(§9.67: 残仕掛設備ｺｰｽを
            # 予定側に持たせ、作業可否フラグを往復ゼロで判定できるように)。
            detail = {
                'lotNo': row['ロット番号'], 'castingNo': row['鋳造番号'],
                'mfgMaterial': row['製造材質'], 'mfgTemper': row['製造調質'],
                'purposeName': row['用途名'],
                'residualCourse': row['残仕掛設備ｺｰｽ'],
                '残仕掛設備ｺｰｽ': row['残仕掛設備ｺｰｽ'],
            }
            conn.execute(
                'INSERT INTO 作業予定 ([設備名],[表示順],[種別],[ロット番号],[検査番号],'
                '[鋳造番号],[予定名称],[明細JSON],[状態],[有効],[登録者ID],[更新者ID],'
                '[登録日時],[更新日時]) '
                # 状態・有効は schedule_repo.plan_add と同じ値にする。
                # 状態は PLAN_REORDERABLE_STATE('予定')、有効はAccess由来の
                # 真値 -1。ここを外すと行は出るのに「予定」扱いされず、
                # 開始ボタンや並べ替えの検証が静かに落ちる(実際に落ちた)。
                "VALUES (?,?,'作業',?,?,?,'',?,'予定',-1,'fixture','fixture',"
                "datetime('now'),datetime('now'))",
                [equipment, order, row['ロット番号'], row['検査番号'],
                 row['鋳造番号'], json.dumps(detail, ensure_ascii=False)])
    conn.commit()


# ---------------------------------------------------------------------------
# マスタDB(db/master.sqlite3)を既知の状態へ戻す（§9.284）
# ---------------------------------------------------------------------------
# **なぜここでやるか。** 共有スケジュールDBと違い、マスタDBは
# git が持っていない（`.gitignore`で`*.sqlite3`）。テストは全員この1つを
# 共有して書き換えるので、**壊した1本が以降ずっと全部を巻き添えにする**。
# 実測では、通しを何度か回しただけで
#   * データソースの表示順が両方0になり、左メニューの先頭が「品質データ」に
#     なった（`aside [data-db-key]`の先頭を押すテストが全部そちらを開き、
#     「分割」「測定」の列も L9000 の分割ロットも無い一覧を見ていた）
#   * 勤務体系「交替勤務(1,2,3直)」が無効になり、どの設備にも紐づかなくなった
#     （直が引けず、現場日の補正・実績データ表・枠の直の候補が全部落ちた）
#   * 操業データ選択肢の「オペレータ」「スプール」「板厚/板幅測定器」が
#     消えた（旧マスタは§9.255 ③で作り直さないので、二度と戻らない）
# という状態になっていた。**足りない行を戻し、テストが作った屑は片付ける。**
# 触っていない行は消さない（テストが自分で作った行はそのテストのもの）。
MASTER = ROOT / 'db' / 'master.sqlite3'

# 左メニューの並び。`db_access._DEFAULT_DATA_SOURCES`の`order`と同じ値。
# `RNEファイル`が空だと`rne_scheduler.jobs()`が1件も返さず、「今すぐ抽出」が
# できない状態（`canRun=false`）になる。テストが空で上書きしていた。
# **抽出テーブル・既定テーブルは触らない**——フィクスチャのDBが持つ表の名前
# （`仕掛`／`品質データ`）はここでは分からず、書き換えると一覧が開けなくなる。
_SOURCE_FIX = (
    ('SIKALOTNOW', 10, '仕掛', 'SIKALOTNOW.RNE', 'sikalotnow.sqlite3',
     'SIKALOTNOW.sqlite3'),
    ('SIKALOTDEF', 20, '品質', 'SIKALOTDEF.RNE', 'sikalotdef.sqlite3',
     'SIKALOTDEF.sqlite3'),
    # 役割「実績」(§9.364)。**行が無ければ足す**——ほかの2つと違い、
    # 既定のデータソース(`db_access._DEFAULT_DATA_SOURCES`)には無いので、
    # UPDATEだけでは1件も当たらない。表の名前は`実績`（`_ACTUAL_TABLE`）。
    # **RNEは持たせない**（空欄）。ランナーは`sikalotact_path`で直接読ませる
    # ので抽出は要らず、**実体の無いRNEを名乗ると「今すぐ抽出」が
    # `canRun=false`になる**——`rne_scheduler.jobs()`は登録された全部の
    # RNEが揃っていることを求めるため、`test_wkbg`の「network運用でも手動
    # 実行は可能」が落ちる（実測。この形で1度落とした）。
    ('SIKALOTACT', 30, '実績', '', '',
     'SIKALOTACT.sqlite3'),
)
# 実績のフィクスチャが持つ表の名前。**抽出テーブル・既定テーブルは
# 触らない**という上の決まりの唯一の例外——この行はここでしか作られない
# ので、名前を入れないと一覧が開けない。
_ACTUAL_TABLE = '実績'
# 網が借りる設備停止（`fix_master`の9b）。名前は`test_scstop`の種と同じものを含む（後片付けで消される側）。
_STOP_FIX_EQ = 'テスト設備A'
_STOP_FIX = (('段取り', '段取り替え', 45), ('', '刃の研磨', 30), ('', '清掃', 15))
# 3直。`日付補正`は§9.195（跨いだ後の時間帯にだけ当てる）。
_SHIFT_NAME = '交替勤務(1,2,3直)'
_SHIFT_SEGMENTS = (('1直', '07:00', '15:00', 10, None),
                   ('2直', '15:00', '23:00', 20, None),
                   ('3直', '23:00', '07:00', 30, -1))
_SHIFT_EQUIPMENT = ('テスト設備A', 'テスト設備B', 'テスト設備C', 'テスト設備D')
# この端末が「スケジュールモードへ入れる」権限（§9.370）。
# **アクセス権限マスタに1行も無いと、既定は「編集可・スケジュール不可」**
# （master_repo._DEFAULT_PERMISSION_FLAGS。触れる範囲が広がる側は安全側に
# 倒す・SCHEDULE_MODE_DESIGN §3.2）。まっさらな取得ではその状態なので
# `POST /api/access-mode {mode:'schedule'}` が403で断られ、画面は編集
# モードのまま開く——俯瞰ボード（`#scBoard`）は `pickerEnabled` が偽だと
# 隠れたままなので、`test_sccat` が `.sc-board-row` を10秒待って落ちた。
# 開発機では過去に手で入れた1行が効いていたので**一度も出なかった**。
#
# **製品のAPIでは入れられない**（§9.322 ①「自分の権限区分は自分では
# 変更できません」。自己昇格を塞ぐ門なので、これは正しい）。だからここが
# 「管理者が登録した1行」の代わりを務める。**誰の・どの端末か**は
# `current_login_id()`／`current_pc_name()`が答える1箇所なので、
# ここでは推測せず**ランナーがAPIから取って環境変数で渡す**
# （`backend`をimportしない・§9.285の追補）。
_PERMISSION_LOGIN_ENV = 'WAVELOG_FIXTURE_LOGIN'
_PERMISSION_PC_ENV = 'WAVELOG_FIXTURE_PC'
_PERMISSION_ROLE = '開発者'
_PERMISSION_FIELD_EQUIPMENT = 'テスト設備A'
# 旧マスタから移した選択肢（§9.221 ②）。旧マスタはもう作られないので、
# 消えたら戻せるのはここだけ。**件数はテストが数える**（test_msteps）。
_CHOICES = {
    'オペレータ': ['作業者%02d' % i for i in range(1, 30)],
    'スプール': ['大', '中', '小'],
    '板厚測定器': ['マイクロメータ', 'ノギス', '非接触'],
    '板幅測定器': ['ノギス', 'スケール', '非接触'],
}
# テストが作って片付けなかった行。**名前で見分けられるものだけ**片付ける
# （反復のたびに増え、実測で設備131件・勤務体系140件まで育っていた）。
# `機能テスト設備%`は test_eqfeature の設備（§9.594）——その網が途中で落ちると有効なまま残り、設備の数・
# 札・俯瞰ボードの行を数える別の網（test_equse・test_workable・test_shift・test_scbalance…）を次々に落とした。
_JUNK_EQUIPMENT = ("設備名 LIKE 'RT%新設備'", "設備名 LIKE 'RT%消える設備'",
                   "設備名 LIKE '回帰_%'", "設備名 LIKE '機能テスト設備%'")
_JUNK_SHIFT = ("名称 LIKE '回帰_%'", "名称 LIKE '複数設備テスト%'")
# テストが作った設備停止の屑（§9.389）。**名前で見分けられるものだけ**
# （§9.284）——内訳を持つ親を消し残すと、次の実行の「件数」がずれる。
# `連動テスト検査%`（test_stopcat）・`RTT%`／`RTE%`（test_sctimes／test_sctimesedit）・`RTM%`（test_stoprulemaster）・
# `RTS%`（test_strictmode）も同じ（§9.594）——網が途中で落ちると有効なまま残り、設備停止の一覧が伸びて
# 「一覧はスクロールしない」（test_scstop）を落とした。どれも頭の字＋数字（プロセス番号・時刻）なので見分けられる。
_JUNK_STOP = ("[名称] LIKE 'FLW%'", "[名称] LIKE 'SSB%'", "[名称] LIKE 'CAP%'",
              "[名称] LIKE '連動テスト検査%'", "[名称] GLOB 'RT[TEMS][0-9]*'")
# 時間の選択肢の種（`schedule_repo.STOP_MINUTES_SEEDS`と同じ並び）。
_STOP_MINUTES_SEEDS = (10, 15, 20, 30, 45, 60, 90, 120, 180, 240)
# テストが作った操業データ項目の屑（§9.362 ⑤の続き）。**通しの開始時に
# 控えを取る前へ効かせる**——ここに残った1行が通し全体の前提になる。
# 実際に `test_opui` の `opui-<pid> 色`（入力方法=タブ）が焼き付き、
# **まったく無関係な `test_scale`** が「コントロールの高さがトークンに
# 収まる」で落ちた（タブの札は器の下罫線1pxぶん低い・§9.229 ⑥）。
# 名前で見分けられる屑だけを消す（§9.284）。
_JUNK_OP_ITEM = ("項目名 LIKE 'opui-%'", "項目名 LIKE 'oppad-%'",
                 "項目名 LIKE '回帰_%'", "項目名 LIKE 'RT%テスト項目'")


def _tables(c) -> set:
    return {r[0] for r in c.execute(
        "SELECT name FROM sqlite_master WHERE type='table'")}


def _builtin_item_groups() -> dict:
    """組み込みの操業データ項目の**群**（組み込みキー → 群名）。

    **`backend`をimportしないこと**（§9.285 の追補）——`_builtin_block_seeds()`
    と同じ理由で、ソースの`BUILTIN_SEEDS`を構文木で読む。種は
    `(組み込みキー, 群, 項目名, 列幅, 必須, 置き場, 群折りたたみ, 表示条件)`で、
    要るのは0・1番目（どちらも素の文字列）。**形が変わったら読み飛ばす**。"""
    import ast
    src_path = ROOT / 'backend' / 'repositories' / 'operation_repo.py'
    try:
        tree = ast.parse(src_path.read_text(encoding='utf-8'))
    except Exception:
        return {}
    out = {}
    for node in tree.body:
        if not isinstance(node, ast.Assign):
            continue
        if not any(getattr(t, 'id', '') == 'BUILTIN_SEEDS' for t in node.targets):
            continue
        if not isinstance(node.value, ast.Tuple):
            continue
        for el in node.value.elts:
            if not isinstance(el, ast.Tuple) or len(el.elts) < 2:
                continue
            try:
                key = ast.literal_eval(el.elts[0])
                grp = ast.literal_eval(el.elts[1])
            except Exception:
                continue
            if isinstance(key, str) and isinstance(grp, str) and key:
                out[key] = grp
    return out


def _builtin_block_seeds() -> dict:
    """既定の帳票ブロックの種（組み込みキー → (`[内容]`, `[内訳列数]`)）。

    **`backend`をimportしないこと**（§9.285 の追補）——`backend.db_access`は
    **import しただけで**`config/local.json`の移行や接続先の解決といった
    処理を走らせる（モジュールの一番下で`_migrate_legacy_path_config()`を
    呼んでいる）。`fix_master()`は**マスタDBへの書き込みトランザクションを
    開いたまま**走るので、そこへ別の接続が割り込むと**検証用の設定が
    中途半端な状態になり、左メニューから仕掛のボタンが消える**（実測:
    `test_maint`が`[data-db-key="SIKALOTNOW"]`を30秒待って落ちた）。

    そこで**ソースの`BUILTIN_SEEDS`を構文木で読む**。種は
    `(組み込みキー, 幅, 行数, 内訳列数, 内容, 種別, 文字)`の並びで、
    ここで要るのは0・3・4番目——どれも素のリテラルなので`ast`で取れる
    （5番目の`AREA_KIND`は名前なので`literal_eval`では読めない。**要る所だけ**
    読むこと）。**形が変わったら黙って読み飛ばす**——間違った位置を読んで
    別の値を書き戻すより、何もしないほうが安全。"""
    import ast
    src_path = ROOT / 'backend' / 'repositories' / 'report_block_repo.py'
    try:
        tree = ast.parse(src_path.read_text(encoding='utf-8'))
    except Exception:
        return {}
    out = {}
    for node in tree.body:
        if not isinstance(node, ast.Assign):
            continue
        if not any(getattr(t, 'id', '') == 'BUILTIN_SEEDS' for t in node.targets):
            continue
        for row in getattr(node.value, 'elts', []):
            elts = getattr(row, 'elts', [])
            if len(elts) != 7:
                continue
            try:
                key = ast.literal_eval(elts[0])
                cols = ast.literal_eval(elts[3])
                content = ast.literal_eval(elts[4])
            except Exception:
                continue
            if isinstance(key, str) and isinstance(cols, int) and isinstance(content, str):
                out[key] = (content, cols)
    return out


def _fix_permission(c, note) -> None:
    """この端末の`アクセス権限マスタ`の1行を「あるべき姿」へ戻す。**冪等**。

    誰の・どの端末かはランナーが`/api/access-mode`から取って環境変数で渡す
    （ここで推測しない・§9.370）。渡っていなければ**黙って諦めず**その旨を
    言って何もしない——推測で別の端末の行を書き換えるほうが遠い赤を生む。
    """
    login = (os.environ.get(_PERMISSION_LOGIN_ENV) or '').strip()
    pc = (os.environ.get(_PERMISSION_PC_ENV) or '').strip()
    if not login and not pc:
        note('  この端末の名乗り（%s / %s）が渡っていないので権限の行は触りません'
             % (_PERMISSION_LOGIN_ENV, _PERMISSION_PC_ENV))
        return
    cols = {r[1] for r in c.execute('PRAGMA table_info([アクセス権限マスタ])')}
    row = c.execute('SELECT [権限ID] FROM [アクセス権限マスタ] '
                    'WHERE [ログインID]=? AND [PC名]=?', [login, pc]).fetchone()
    if row is None:
        c.execute('INSERT INTO [アクセス権限マスタ] ([ログインID],[PC名],[表示順],'
                  '[登録者ID],[更新者ID],[登録日時],[更新日時]) '
                  "VALUES (?,?,10,'fixture','fixture',"
                  "datetime('now'),datetime('now'))", [login, pc])
        row = c.execute('SELECT [権限ID] FROM [アクセス権限マスタ] '
                        'WHERE [ログインID]=? AND [PC名]=?', [login, pc]).fetchone()
    sets = [('編集可否', 1), ('有効', -1)]
    # 後から足った列（§9.216「無ければ足す」）は、**在るときだけ**書く。
    for name, value in (('スケジュール可否', 1), ('現場段取り可否', 1),
                        ('現場段取り対象設備', _PERMISSION_FIELD_EQUIPMENT),
                        ('権限区分', _PERMISSION_ROLE)):
        if name in cols:
            sets.append((name, value))
    c.execute('UPDATE [アクセス権限マスタ] SET '
              + ','.join('[%s]=?' % n for n, _ in sets)
              + ' WHERE [権限ID]=?',
              [v for _, v in sets] + [row[0]])


def fix_master(quiet: bool = False) -> None:
    """マスタDBの「テストが当てにしている行」を戻す。**冪等**。"""
    if not MASTER.exists():
        return
    note = (lambda *a: None) if quiet else print
    with sqlite3.connect(MASTER) as c:
        have = _tables(c)
        # 1) 左メニューの並び（先頭が「仕掛」であること）
        if 'データソースマスタ' in have:
            for key, order, purpose, rne, out, share in _SOURCE_FIX:
                exists = c.execute('SELECT 1 FROM [データソースマスタ] WHERE [キー]=?',
                                   [key]).fetchone()
                if not exists:
                    # 実績(§9.364)はここでしか作られない。表の名前まで入れる。
                    c.execute('INSERT INTO [データソースマスタ] ([キー],[表示名],'
                              '[抽出テーブル],[既定テーブル],[登録者ID],[更新者ID],'
                              '[登録日時],[更新日時]) '
                              "VALUES (?,?,?,?,'fixture','fixture',"
                              "datetime('now'),datetime('now'))",
                              [key, purpose, _ACTUAL_TABLE, _ACTUAL_TABLE])
                c.execute('UPDATE [データソースマスタ] SET [表示順]=?,[有効]=-1,'
                          '[一覧表示]=-1,[役割]=?,[RNEファイル]=?,[出力ファイル]=?,'
                          '[共有パス]=?,[読み方]=? WHERE [キー]=?',
                          [order, purpose, rne, out, share, '', key])
        # 2) 設備（テストが主役に使う4つ）と、屑の片付け
        if '設備マスタ' in have:
            for nm in _SHIFT_EQUIPMENT:
                if not c.execute('SELECT 1 FROM [設備マスタ] WHERE [設備名]=?',
                                 [nm]).fetchone():
                    c.execute('INSERT INTO [設備マスタ] ([設備名],[表示順],[有効],'
                              '[登録者ID],[更新者ID],[登録日時],[更新日時]) '
                              "VALUES (?,10,-1,'fixture','fixture',"
                              "datetime('now'),datetime('now'))", [nm])
                else:
                    c.execute('UPDATE [設備マスタ] SET [有効]=-1 WHERE [設備名]=?', [nm])
            for w in _JUNK_EQUIPMENT:
                c.execute('DELETE FROM [設備マスタ] WHERE ' + w)
        # 2a) この端末の権限（スケジュールモードへ入れること）
        if 'アクセス権限マスタ' in have:
            _fix_permission(c, note)
        # 2b) テストが作った操業データ項目の屑（上の理由）
        if '操業データ項目マスタ' in have:
            for w in _JUNK_OP_ITEM:
                n = c.execute('DELETE FROM [操業データ項目マスタ] WHERE ' + w).rowcount
                if n:
                    note('  操業データ項目の屑を%d件片付けました (%s)' % (n, w))
        # 2c) 完了突合の行（§9.367）。**行が消えていたら移行の目印を外す**
        #     ——旧い突合キーからの移行は「一度きり」なので、行を消した網が
        #     あると二度と戻らない（実績としての変換が全部止まる）。ここで
        #     目印を外しておけば、次のサーバー起動が作り直す。**行を直に
        #     作らないこと**——作り方は`master_repo.migrate_finish_join()`の
        #     1箇所で、2つ持つと片方だけ古い形になる。
        if ({'クエリ結合マスタ', 'パス設定マスタ'} <= have
                and '用途' in {r[1] for r in
                               c.execute('PRAGMA table_info([クエリ結合マスタ])')}):
            n = c.execute("SELECT COUNT(*) FROM [クエリ結合マスタ] "
                          "WHERE [用途]='完了突合'").fetchone()[0]
            if not n:
                got = c.execute("DELETE FROM [パス設定マスタ] "
                                "WHERE [設定キー]='__finish_join_migrated__'").rowcount
                if got:
                    note('  完了突合の行が無いので、移行の目印を外しました'
                         '（次の起動で作り直します）')
        # 2d) 実績の置き場とBOX実績の完了突合（§9.595）。**起動の一度きりの登録**は検証用マスタにも
        #     入るが、網の前提（完了突合は1件・仕掛のフィクスチャにBOX番号は無い・置き場は社内の共有）を
        #     崩す——完了突合が2件になり、止めたはずの突合が別の定義で完了させる（実測で12件落ちた）。
        #     **登録した行だけ片付け、目印は立てたまま**にする（作り直させない）。登録の作り方と
        #     突き合わせは`test_boxactual`が一時のマスタ・一時の置き場で見る。
        if {'クエリ結合マスタ', 'データソースマスタ', 'パス設定マスタ'} <= have:
            n = (c.execute("DELETE FROM [クエリ結合マスタ] WHERE [登録者ID]='migrate:box-actual'").rowcount
                 + c.execute("DELETE FROM [データソースマスタ] "
                             "WHERE [登録者ID]='migrate:actual-folder'").rowcount)
            for mark in ('__actual_folder_registered__', '__box_actual_join_registered__'):
                c.execute("INSERT OR IGNORE INTO [パス設定マスタ] ([設定キー],[設定値],[登録者ID],[更新者ID],"
                          "[登録日時],[更新日時]) VALUES (?,'done','fixture','fixture',"
                          "datetime('now'),datetime('now'))", [mark])
            if n:
                note('  起動が登録した実績の置き場・BOX実績突合を%d件片付けました（目印は残す）' % n)
        # 3) 勤務体系＋勤務区分＋設備の紐づけ
        if {'勤務体系マスタ', '勤務区分マスタ'} <= have:
            for w in _JUNK_SHIFT:
                c.execute('DELETE FROM [勤務区分マスタ] WHERE [勤務体系ID] IN '
                          '(SELECT [勤務体系ID] FROM [勤務体系マスタ] WHERE ' + w + ')')
                if '勤務体系設備マスタ' in have:
                    c.execute('DELETE FROM [勤務体系設備マスタ] WHERE [勤務体系ID] IN '
                              '(SELECT [勤務体系ID] FROM [勤務体系マスタ] WHERE ' + w + ')')
                c.execute('DELETE FROM [勤務体系マスタ] WHERE ' + w)
            # 同じ名前の体系が何本も積まれるので、**区分を持つ1本だけ残す**。
            rows = [r[0] for r in c.execute(
                'SELECT [勤務体系ID] FROM [勤務体系マスタ] WHERE [名称]=? '
                'ORDER BY [勤務体系ID]', [_SHIFT_NAME])]
            keep = None
            for pid in rows:
                n = c.execute('SELECT COUNT(*) FROM [勤務区分マスタ] WHERE [勤務体系ID]=?',
                              [pid]).fetchone()[0]
                if n >= len(_SHIFT_SEGMENTS):
                    keep = pid
                    break
            if keep is None and rows:
                keep = rows[0]
            if keep is None:
                c.execute('INSERT INTO [勤務体系マスタ] ([適用設備],[名称],[表示順],[有効],'
                          '[登録者ID],[更新者ID],[登録日時],[更新日時]) '
                          "VALUES ('',?,10,-1,'fixture','fixture',"
                          "datetime('now'),datetime('now'))", [_SHIFT_NAME])
                keep = c.execute('SELECT last_insert_rowid()').fetchone()[0]
            for pid in rows:
                if pid != keep:
                    c.execute('DELETE FROM [勤務区分マスタ] WHERE [勤務体系ID]=?', [pid])
                    if '勤務体系設備マスタ' in have:
                        c.execute('DELETE FROM [勤務体系設備マスタ] WHERE [勤務体系ID]=?', [pid])
                    c.execute('DELETE FROM [勤務体系マスタ] WHERE [勤務体系ID]=?', [pid])
            c.execute('UPDATE [勤務体系マスタ] SET [有効]=-1 WHERE [勤務体系ID]=?', [keep])
            for nm, st, ed, od, off in _SHIFT_SEGMENTS:
                hit = c.execute('SELECT [勤務区分ID] FROM [勤務区分マスタ] '
                                'WHERE [勤務体系ID]=? AND [名称]=?', [keep, nm]).fetchone()
                if hit:
                    c.execute('UPDATE [勤務区分マスタ] SET [開始時刻]=?,[終了時刻]=?,'
                              '[表示順]=?,[有効]=-1,[日付補正]=? WHERE [勤務区分ID]=?',
                              [st, ed, od, off, hit[0]])
                else:
                    c.execute('INSERT INTO [勤務区分マスタ] ([勤務体系ID],[名称],[開始時刻],'
                              '[終了時刻],[表示順],[有効],[日付補正],[登録者ID],[更新者ID],'
                              '[登録日時],[更新日時]) '
                              "VALUES (?,?,?,?,?,-1,?,'fixture','fixture',"
                              "datetime('now'),datetime('now'))",
                              [keep, nm, st, ed, od, off])
            if '勤務体系設備マスタ' in have:
                for nm in _SHIFT_EQUIPMENT:
                    if not c.execute('SELECT 1 FROM [勤務体系設備マスタ] '
                                     'WHERE [勤務体系ID]=? AND [設備名]=?',
                                     [keep, nm]).fetchone():
                        c.execute('INSERT INTO [勤務体系設備マスタ] ([勤務体系ID],[設備名],'
                                  '[登録者ID],[更新者ID],[登録日時],[更新日時]) '
                                  "VALUES (?,?,'fixture','fixture',"
                                  "datetime('now'),datetime('now'))", [keep, nm])
        # 4) 旧マスタから移した選択肢（消えたら戻せるのはここだけ）
        if '操業データ選択肢マスタ' in have:
            for name, values in _CHOICES.items():
                n = c.execute('SELECT COUNT(*) FROM [操業データ選択肢マスタ] '
                              'WHERE [選択肢名]=? AND [有効]=-1', [name]).fetchone()[0]
                if n:
                    continue
                for i, v in enumerate(values, 1):
                    c.execute('INSERT INTO [操業データ選択肢マスタ] ([選択肢名],[値],[表示順],'
                              '[有効],[対象設備],[登録者ID],[更新者ID],[登録日時],[更新日時]) '
                              "VALUES (?,?,?,-1,'','fixture','fixture',"
                              "datetime('now'),datetime('now'))", [name, v, i * 10])
                note(f'  選択肢「{name}」を{len(values)}件戻しました')
        # 4b) 組み込みの欄に焼き付いた役割の置き土産（§9.300 ③）
        # 設定窓の役割の`<select>`は**効いている役割**（＝組み込みキー由来の
        # 暫定値）を選んだ状態で開くので、組み込みの欄を1回開いて保存した
        # 回のぶんだけ`[役割]`が明示として残る。明示になった暫定は
        # `role_holders()`で二度と下がらないので、**test_opuiの4件が
        # 実行をまたいで永久に落ち続けていた**（実測: オペレータ・スプール・
        # コイル止め・縦割数の4行が`更新者ID='opui-<pid>'`で汚れていた）。
        # 本体は`stored_role()`で塞いだが、**既に汚れたマスタは戻す**。
        if '操業データ項目マスタ' in have:
            n = c.execute('UPDATE [操業データ項目マスタ] SET [役割]=NULL '
                          "WHERE [組み込みキー] IS NOT NULL AND [組み込みキー]<>'' "
                          'AND [役割]=[組み込みキー]').rowcount
            if n:
                note('  組み込みの欄へ焼き付いた役割を%d件戻しました' % n)
        # 5) 「みんなのもの／自分だけ」の置き土産（§9.259・§9.274 追補）
        # **行が有る＝その人はその一覧で個人設定を使う**ので、1行残るだけで
        # 以降の全テストが「保存したのにマスタに入っていない」を見ることに
        # なる（実測: `root`の`list:SIKALOTNOW:仕掛`が残っていて、
        # test_collayout の7件・test_lcpanel の8件がそれで落ちていた）。
        # **丸ごと空にする**——ここは「どちらを使うか」の覚えだけで、
        # 中身（列の並び・幅）は列レイアウトマスタが持つ。
        if '列レイアウト個人設定マスタ' in have:
            c.execute('DELETE FROM [列レイアウト個人設定マスタ]')
        # 6) 列の見せ方そのものの置き土産（§9.121）
        # ランナーの`resetcontent`は`timeline:`／`print:`／`report:`だけを
        # 戻していて、**一覧（`list:<DB>:<表>`）が抜けていた**。test_collayout は
        # 毎回「2列目を非表示にする」ので、**回すたびに1列ずつ隠れていき**、
        # やがて見出しが3つを切って`waitForFunction`が時間切れになる
        # （実測: 10件まで進んで FATAL）。**保存は全置換なので消せば既定へ戻る。**
        if '列レイアウトマスタ' in have:
            c.execute("DELETE FROM [列レイアウトマスタ] WHERE [対象] LIKE 'list:%' "
                      "OR [対象]='records:list' OR [対象] LIKE 'timeline:%' "
                      "OR [対象] LIKE 'print:%' OR [対象] LIKE 'report:%'")
        # 7) 既定の帳票ブロックの中身の置き土産（§9.285 ②）
        # 塊の`[内容]`は**種の値へ戻す**。ランナーの`resetcontent`は
        # `contentEditable`が偽の塊だけを空にしていたので、§9.285 ②で
        # `寸法（オーダー／製造）`等が編集できるようになった瞬間に
        # **その4つの置き土産だけが残る**ようになった（実際に残り、盤を
        # 開くといきなり18マス入っていた）。**「触ってよいか」ではなく
        # 「種は何か」で戻すこと**——判定はサーバーの1箇所が持つ。
        # 8) 登録フィルタの置き土産（§9.286 ①）
        # フィルタ系のテストは自分で作った登録を`finally`で消すが、**途中で
        # 落ちた回のぶんは残る**（実測: `fumtctis6m-S1`のような屑が絞り込み
        # バーの札として毎回並んでいた）。フィクスチャは登録フィルタを
        # **1件も持たない**のが正しい姿——どのテストも要るものは自分で作る。
        # **個人設定（印）も一緒に消す**（残すと消えた登録の印だけが残る）。
        for t in ('フィルタプリセットマスタ', 'フィルタ個人設定マスタ'):
            if t in have:
                c.execute(f'DELETE FROM [{t}]')
        # 4c) 群が空になった組み込みの操業データ項目（§9.305 ①の追補）
        # 盤は掴んで群を移せるので、**途中で落ちた回のぶんは群が空のまま残る**。
        # 群が空の項目は測定画面で「その他」に落ちるので、**見出しの並びが
        # 1つずれる**——実測: `スプール`の群が空になっていて、test_msteps の
        # 「見出しの先頭は誰が→形→機材→いつもと同じの順」が落ちた
        # （壊れ方が遠く、原因はマスタの1セル。§9.284と同じ形）。
        # **戻すのは組み込みの項目だけ**——現場が作った項目の群まで
        # 決め打ちで書くと、意図して空にした行を上書きしてしまう。
        if '操業データ項目マスタ' in have:
            for key, grp in _builtin_item_groups().items():
                c.execute("UPDATE [操業データ項目マスタ] SET [群]=? "
                          "WHERE [組み込みキー]=? AND COALESCE([群],'')=''",
                          [grp, key])
        # 8c) 選択肢の親子（§9.306）。**フィクスチャは親子を1本も持たない**
        # のが正しい姿——要るものは各テストが自分で張って`finally`で外す。
        # 1本残ると、その子のまとまりを使う欄の候補が**全テストで絞られた
        # まま**になり、しかも落ちるのは選択肢と無関係な網（§9.284と同じ形）。
        if '選択肢リンクマスタ' in have:
            c.execute('DELETE FROM [選択肢リンクマスタ]')
        # 8b) 入力値の丸め（§9.307）。**測定項目マスタは廃止した**
        # ——操業データ項目マスタの「刻み」と重複していた（利用者の指摘
        # 「『入力値の丸め』マスタが『操業データ項目』マスタと被っており…
        # 今のままなら特に必要ないです」）。検証用のDBには作られた表が
        # 残っているので落とす——生の表の一覧に出ると、**もう読まない
        # マスタを直せるように見える**（§4）。
        if '測定項目マスタ' in have:
            c.execute('DROP TABLE [測定項目マスタ]')
        # 8d) 行・列の出し方（§9.309）。既定へ戻す。
        if '帳票ブロックマスタ' in have:
            try:
                c.execute("UPDATE [帳票ブロックマスタ] SET [最大表示]=''")
            except Exception:
                pass
        # 9) 自作の帳票ブロックの置き土産（§9.304）
        # 塊が1つ残るだけで**紙の中身がまるごと変わる**——並びに載っていない
        # 自作の塊は末尾へ回るので、紙がA4を超えて2枚ぶんに伸びる（実測:
        # 手元の確認スクリプトが残した`fbprobe847936`が row40/span5 に居座り、
        # test_rpprint の「刷る紙はぴったりA4」が210×329.8mmで落ちていた）。
        # しかも**壊れ方が遠い**——落ちるのは印刷の網で、原因はマスタの1行。
        # `resetcontent`が戻すのは`report:<設備>`（どう並べるか）だけで、
        # **何が在るか**はここにしか無い。テストは自分で作った塊を`finally`で
        # 消すが、途中で落ちた回と**手元の確認スクリプト**のぶんは残る
        # （§9.121。今回の元凶がまさにそれ）。
        # **見分けは`[組み込みキー]`**——空＝自作。フィクスチャのマスタは
        # 自作の塊を**1件も持たない**のが正しい姿で、要るものは各テストが
        # 自分で作る（`fix_master()`は1本ごとに走るので、走っている最中の
        # テストが作った塊は巻き添えにならない）。
        if '帳票ブロックマスタ' in have:
            c.execute("DELETE FROM [帳票ブロックマスタ] "
                      "WHERE COALESCE([組み込みキー],'')=''")
        if '帳票ブロックマスタ' in have:
            for key, (content, cols) in _builtin_block_seeds().items():
                c.execute('UPDATE [帳票ブロックマスタ] SET [内容]=?,[内訳列数]=? '
                          'WHERE [組み込みキー]=? AND ([内容] IS NOT ? OR '
                          'COALESCE([内訳列数],0) IS NOT ?)',
                          [content, cols, key, content, cols])
        # 9b) 設備停止の内訳と時間の選択肢（§9.389）。**名前で見分けられる屑**
        #     だけ消し、時間の種は足りなければ戻す（Rust の`stop_minutes::ensure`は
        #     表が無いときしか種を入れないので、全部消されると二度と戻らない）。
        if '設備停止マスタ' in have and '設備停止サブカテゴリマスタ' in have:
            for w in _JUNK_STOP:
                junk = [r[0] for r in c.execute(
                    'SELECT [停止理由ID] FROM [設備停止マスタ] WHERE ' + w).fetchall()]
                for sid in junk:
                    c.execute('DELETE FROM [設備停止サブカテゴリマスタ] '
                              'WHERE [停止理由ID]=?', [sid])
                    c.execute('DELETE FROM [設備停止マスタ] WHERE [停止理由ID]=?', [sid])
            # 親を失った内訳（親だけ消した本の置き土産）。
            c.execute('DELETE FROM [設備停止サブカテゴリマスタ] WHERE [停止理由ID] '
                      'NOT IN (SELECT [停止理由ID] FROM [設備停止マスタ])')
            # 網が「借りる」停止内容（`test_actualmatch`の`add_stop`は検証用設備の先頭の1件を使う）。
            # **論理削除で全部消えていた**（実測 2026-10-13: テスト設備Aの8件がすべて`有効=0`）——
            # `test_scstop`の後片付けが同じ名前の元からの行（段取り替え・清掃）まで消し、ほかの本も
            # 借りた行を消して、借りる先が1件も無くなっていた。**足りなければ戻す**。
            # **中身（分類・標準所要分）も定義へ戻す**（§9.598 1g）——手で確かめたときに「刃の研磨」を保全・20分へ
            # 書き換えたまま残り、`test_scstop`が「保全 2件」の所を3件と数えて、元のコードでも落ちていた（実測 2026-10-13）。
            for category, name, minutes in _STOP_FIX:
                row = c.execute('SELECT [停止理由ID] FROM [設備停止マスタ] WHERE [設備名]=? AND [名称]=?',
                                [_STOP_FIX_EQ, name]).fetchone()
                if row:
                    n = c.execute('UPDATE [設備停止マスタ] SET [有効]=-1,[分類]=?,[標準所要分]=? WHERE [停止理由ID]=? '
                                  'AND ([有効] IS NULL OR [有効]=0 OR IFNULL([分類],\'\')<>? OR IFNULL([標準所要分],-1)<>?)',
                                  [category, minutes, row[0], category, minutes]).rowcount
                else:
                    n = c.execute("INSERT INTO [設備停止マスタ] ([設備名],[分類],[名称],[標準所要分],"
                                  "[表示順],[有効],[登録者ID],[更新者ID],[登録日時],[更新日時]) "
                                  "VALUES (?,?,?,?,0,-1,'fixture','fixture',datetime('now'),datetime('now'))",
                                  [_STOP_FIX_EQ, category, name, minutes]).rowcount
                if n:
                    note(f'  設備停止「{name}」を使える状態へ戻しました')
        if '設備停止時間マスタ' in have:
            for m in _STOP_MINUTES_SEEDS:
                row = c.execute('SELECT [時間ID] FROM [設備停止時間マスタ] '
                                'WHERE abs([分]-?)<0.05', [float(m)]).fetchone()
                if row:
                    c.execute('UPDATE [設備停止時間マスタ] SET [有効]=-1 WHERE [時間ID]=?',
                              [row[0]])
                else:
                    c.execute('INSERT INTO [設備停止時間マスタ] ([分],[表示順],[有効],'
                              '[登録者ID],[更新者ID],[登録日時],[更新日時]) '
                              "VALUES (?,?,-1,'fixture','fixture',"
                              "datetime('now'),datetime('now'))",
                              [float(m), int(m)])
        # 10) 半自動の塊の「既定セル」再種まき（§9.320-E の追補）
        # 上のUPDATEは`_builtin_block_seeds()`（＝`BUILTIN_SEEDS`の`[内容]`）
        # へ戻すので、**既定セルしか持たない4塊**（品質等級・寸法・品質情報・
        # 母材実績。`BUILTIN_SEEDS`では`content=''`）は毎回**空へ**戻る
        # ——これは意図どおり（§9.121。テストが組んだ中身を次回へ持ち越さない）。
        # だが空にするだけでは足りない——アプリ側の一度きりの移行
        # （`report_block_repo.seed_default_cells()`）は`__rb_default_cells_
        # 　seeded__`という**パス設定マスタの目印**で「もう済んだ」と判断して
        # おり、フィクスチャがマスタを戻しても目印は残ったまま。目印が残ると
        # 空にした4塊へ**二度と種が入らず**、`列数を変えると紙の列が実際に
        # 変わる`ようなテストが「読み込む前から空」で落ちる。
        # **ここではAPI経由の再種まきを呼ばない**——`report_block_repo`は
        # `db_access`をimportしているだけで設定移行が走り、`fix_master()`が
        # 書き込みトランザクションを開いたまま別の接続が割り込むことになる
        # （`_builtin_block_seeds()`の注記と同じ理由・実際に踏んだ罠）。
        # **目印だけ消す**——次にサーバー自身が`/api/report-block-master`を
        # 読んだ瞬間、`ensure_table()`がサーバー自身の安全な接続で種をまき
        # 直す（`block_rows()`は呼ばれるたびに`ensure_table()`を通るので、
        # 起動直後の1回を待つ必要が無い）。
        if 'パス設定マスタ' in have:
            c.execute("DELETE FROM [パス設定マスタ] "
                      "WHERE [設定キー]='__rb_default_cells_seeded__'")
        c.commit()


def main() -> int:
    if not SHARE.exists():
        print(f'!! フィクスチャがありません: {SHARE}', file=sys.stderr)
        return 1
    with sqlite3.connect(SHARE) as conn:
        if '--show' in sys.argv:
            print(f'{SHARE}:')
            show(conn)
            return 0
        print('作り直す前:')
        show(conn)
        seed(conn)
        print('作り直した後:')
        show(conn)
    fix_master()
    return 0


if __name__ == '__main__':
    raise SystemExit(main())
