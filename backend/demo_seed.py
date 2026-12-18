"""demo_seed.py: デモモードの仮データを作る（§9.737・利用者の指示「ローカルの仮データベースやマスタで対応」）。

デモモード（`paths.demo_active()`）は、マスタの置き場を3つ（db_dir・master_db_path・records_db_path）だけ
デモ用の置き場（`paths.demo_root()/db`）へ差し替える。共有へ向かう置き場（仕掛・品質・共有スケジュール）は
**マスタの「パス設定マスタ」から来る**ので、デモのマスタが空のままだと「設定されていません」の画面になる。
ここで次の3つを**デモの置き場の中にだけ**作る:

  1. 仮の読み取り元（仕掛・品質データ・前工程実績の sqlite3）
  2. デモのマスタの「パス設定マスタ」（上の3つ＋共有スケジュールの置き場＝デモの置き場の中）
  3. デモのマスタの「設備マスタ」（デモ設備A・B）

**実運用の物へは1つも触れない**: 書く先は`paths.demo_root()`の下だけ。マスタへ書くときも、本物の`DBS`ではなく
デモのマスタのパスで開いた接続に書く（本物のマスタを掴んだまま呼ばれても取り違えない）。
作り直しは冪等（印`seed.json`の版が同じなら何もしない・`reset=True`で全部消して作り直す）。
読み手が増えるぶんにはよいが、**書き手はここだけ**（デモの置き場の中の物）。
"""
import json
import random
import shutil
import sqlite3

from . import paths
from .db_access import _LEGACY_PURPOSE_BY_KEY, connect, ensure_path_config_table, seed_data_sources, set_path_config
from .quiet import quiet
from .repositories import schedule_repo
from .repositories.master_repo import equipment_door

SEED_VERSION = 2
MARK = 'seed.json'
EQUIPMENTS = ('デモ設備A', 'デモ設備B')
LOTS_PER_EQUIPMENT = 24
PLAN_PER_EQUIPMENT = 6  # 共有スケジュールへ入れる仮の予定（設備ごと・先頭のロットから）
PLAN_MINUTES = 45

_MATERIALS = (('A5052', 'H34'), ('A3003', 'H14'), ('A1100', 'H24'), ('A6061', 'T6'), ('SUS304', '2B'))
_PURPOSES = ('一般用材', '電装用材', '建材用', '食器用', '自動車部品用')
_CUSTOMERS = ('取引先A', '取引先B', '取引先C', '取引先D')
_DELIVERIES = ('納入先A', '納入先B', '納入先C')

_NOW_DDL = ('CREATE TABLE 仕掛([ロット番号] text,[鋳造番号] text,[製造材質] text,[製造調質] text,[用途名] text,'
            '[BOX設計_設備名] text,[検査番号] text,[オーダー番号] text,[取引先] text,[納入先] text,'
            '[設計_設備ｺｰｽ] text,[実績_設備ｺｰｽ] text,[残仕掛設備ｺｰｽ] TEXT,[ｺﾝﾏ5本ｶｰﾄﾞ区分] INTEGER'
            + ''.join(f',[親子管理_子カード{i}] REAL' for i in range(1, 11))
            + ''.join(f',[コンマ5本分割_切断巾{i}] REAL' for i in range(1, 11)) + ')')
_DEF_DDL = '品質データ(ロット番号 text,鋳造番号 text,製造材質 text,検査結果 text,公差判定 text,測定者 text)'
_ACT_DDL = ('[実績] ([ロット番号] TEXT,[鋳造番号] TEXT,[前工程実績_作業終了_日付] TEXT,[前工程実績_設備名] TEXT,'
            '[前工程実績_数量] INTEGER,[材料ロット] TEXT,[前工程実績_作業終了_日時] TEXT)')


def source_dir():
    return paths.demo_root() / 'source'


def share_file():
    """デモの共有スケジュール（実際は手元の1ファイル）。ファイルが無ければアプリが作る。"""
    return paths.demo_root() / 'share' / 'schedule.sqlite3'


def master_file():
    return paths.demo_root() / 'db' / 'master.sqlite3'


def lots(seed=20260101):
    """仮のロット。同じ種なら同じ中身（再現できる）。戻り値: [(行の値の辞書)]。"""
    rng = random.Random(seed)
    out = []
    n = 0
    for eq_i, eq in enumerate(EQUIPMENTS):
        for k in range(LOTS_PER_EQUIPMENT):
            n += 1
            mat, tmp = _MATERIALS[rng.randrange(len(_MATERIALS))]
            course = 'C%d' % (1 + rng.randrange(3))
            out.append({
                'ロット番号': 'D%04d' % n, '鋳造番号': 'DC%03d' % (1 + n % 40), '製造材質': mat, '製造調質': tmp,
                '用途名': _PURPOSES[rng.randrange(len(_PURPOSES))], 'BOX設計_設備名': eq,
                '検査番号': 'DK%04d' % n, 'オーダー番号': 'DJ%d' % (1 + n // 4),
                '取引先': _CUSTOMERS[rng.randrange(len(_CUSTOMERS))],
                '納入先': _DELIVERIES[rng.randrange(len(_DELIVERIES))],
                '設計_設備ｺｰｽ': course, '実績_設備ｺｰｽ': course, '残仕掛設備ｺｰｽ': '%s %s' % (eq, course)})
    return out


def _make(path, ddl, table, rows, cols):
    path.parent.mkdir(parents=True, exist_ok=True)
    if path.exists():
        path.unlink()
    c = sqlite3.connect(str(path))
    try:
        c.execute(ddl if ddl.startswith('CREATE') else 'CREATE TABLE ' + ddl)
        if rows:
            c.executemany('INSERT INTO [%s] (%s) VALUES (%s)' % (table, ','.join('[%s]' % k for k in cols),
                                                                  ','.join('?' * len(cols))),
                          [[r[k] for k in cols] for r in rows])
        c.commit()
    finally:
        c.close()


def make_sources():
    """仮の読み取り元の3ファイルを作る。戻り値: {'now','def','act'}のパス。"""
    d = source_dir()
    rows = lots()
    now_cols = ('ロット番号', '鋳造番号', '製造材質', '製造調質', '用途名', 'BOX設計_設備名', '検査番号', 'オーダー番号',
                '取引先', '納入先', '設計_設備ｺｰｽ', '実績_設備ｺｰｽ', '残仕掛設備ｺｰｽ')
    _make(d / 'sikalotnow_demo.sqlite3', _NOW_DDL, '仕掛', rows, now_cols)
    quality = [{'ロット番号': r['ロット番号'], '鋳造番号': r['鋳造番号'], '製造材質': r['製造材質'],
                '検査結果': '合格', '公差判定': 'OK', '測定者': '検査員%d' % (1 + i % 3)} for i, r in enumerate(rows)]
    _make(d / 'sikalotdef_demo.sqlite3', _DEF_DDL, '品質データ', quality,
          ('ロット番号', '鋳造番号', '製造材質', '検査結果', '公差判定', '測定者'))
    _make(d / 'sikalotact_demo.sqlite3', _ACT_DDL, '実績', [], ('ロット番号',))
    return {'now': d / 'sikalotnow_demo.sqlite3', 'def': d / 'sikalotdef_demo.sqlite3',
            'act': d / 'sikalotact_demo.sqlite3'}


def path_values(files):
    """デモのマスタの「パス設定マスタ」へ書く値。共有へ向かう物が1つも無いこと（`test_demomode`が見張る）。"""
    return {'sikalot_source': 'local', 'sikalotnow_path': str(files['now']), 'sikalotdef_path': str(files['def']),
            'sikalotact_path': str(files['act']), 'schedule_share_path': str(share_file())}


def seed_master(values, uid='demo'):
    """デモのマスタへ書く（本物の`DBS`ではなくデモのパスで開く）。"""
    m = master_file()
    m.parent.mkdir(parents=True, exist_ok=True)
    with connect(m, False, 'sqlite') as c:
        ensure_path_config_table(c)
        for k, v in values.items():
            set_path_config(c, k, v, uid)
        # データソース2件（仕掛・品質）と、その役割。新しいマスタの種は役割を持たない（役割の無い仕掛は「閲覧のみ」になる）。
        seed_data_sources(c)
        for key, role in _LEGACY_PURPOSE_BY_KEY.items():
            c.execute('UPDATE [データソースマスタ] SET [役割]=? WHERE [キー]=?', [role, key])
        c.commit()
        return _try_equipment(c, uid)


def _try_equipment(c, uid='demo'):
    """デモの仮のマスタへ設備を入れる。**書くのは Rust の口**（§9.754・デモの置き場のファイルを渡す）。口を呼べなければ後回し（印に equipment:false・次に入るとき入れ直す）。"""
    try:
        return equipment_door(c, {'op': 'seed', 'names': list(EQUIPMENTS), 'uid': uid}) is not None
    except ValueError as e:
        quiet('デモの設備を入れられない（口が断った・次に入るとき入れ直す）', e)
        return False


def seed_plan(uid='demo'):
    """デモの共有スケジュール（手元の1ファイル）へ仮の予定を入れる。**書くのは予定の口（Rust）の1か所**（§9.732）。
    口を呼べなければ`PlanWriteUnavailable`のまま呼び手へ返す（印を立てずに、次に入るとき作り直す）。"""
    share = share_file()
    share.parent.mkdir(parents=True, exist_ok=True)
    if share.exists():
        share.unlink()  # 途中で止まった入れ残しを持ち越さない（デモの置き場の中の物だけ）
    c = sqlite3.connect(str(share))
    try:
        schedule_repo.ensure_plan_table(c)
        taken = {eq: 0 for eq in EQUIPMENTS}
        for r in lots():
            eq = r['BOX設計_設備名']
            if taken[eq] >= PLAN_PER_EQUIPMENT:
                continue
            taken[eq] += 1
            schedule_repo.plan_add(c, eq, '作業', uid, lot_no=r['ロット番号'], inspection_no=r['検査番号'],
                                   casting_no=r['鋳造番号'], detail=dict(r), estimate_minutes=PLAN_MINUTES)
    finally:
        c.close()


def _mark():
    try:
        return json.loads((paths.demo_root() / MARK).read_text(encoding='utf-8'))
    except Exception as e:
        quiet('デモの印を読めない（まだ作っていないとして作り直す）', e)
        return {}


def seeded():
    return _mark().get('version') == SEED_VERSION


def equipment_seeded():
    """仮の設備まで入っているか（設備マスタの口＝Rust を呼べない環境では後回しにして印へ残す）。"""
    return bool(_mark().get('equipment', True))


def plan_seeded():
    """仮の予定まで入っているか（予定の口＝Rust を呼べない環境では、仮の予定だけ後回しにして印へ残す）。"""
    return bool(_mark().get('plan'))


def _retry_equipment():
    m = master_file()
    with connect(m, False, 'sqlite') as c:
        return _try_equipment(c)


def _try_plan():
    try:
        seed_plan()
        return True
    except schedule_repo.PlanWriteUnavailable as e:
        quiet('デモの仮の予定を入れられない（予定の口を呼べない・次に入るとき入れ直す）', e)
        return False


def build(reset=False):
    """デモの置き場に仮データを作る。戻り値: 作ったか（済んでいて何もしなければ False）。"""
    root = paths.demo_root()
    if reset and root.exists():
        shutil.rmtree(root)
    if seeded():
        # 口を呼べなくて後回しにした分（仮の設備・仮の予定）を、呼べるようになったら入れる
        eq = equipment_seeded() or _retry_equipment()
        plan = plan_seeded() or _try_plan()
        if (eq, plan) != (equipment_seeded(), plan_seeded()):
            (root / MARK).write_text(json.dumps({'version': SEED_VERSION, 'plan': plan, 'equipment': eq}, ensure_ascii=False), encoding='utf-8')
        return False
    files = make_sources()
    eq = seed_master(path_values(files))
    plan = _try_plan()
    root.mkdir(parents=True, exist_ok=True)
    (root / MARK).write_text(json.dumps({'version': SEED_VERSION, 'plan': plan, 'equipment': eq}, ensure_ascii=False), encoding='utf-8')
    return True
