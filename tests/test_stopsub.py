"""test_stopsub.py: 設備停止の内訳（サブカテゴリ）と時間の選択肢（§9.389）

利用者の指示:
  「設備停止マスタにサブカテゴリを登録できるようにしてください。例えば、
   刃組待ちだったら、ゴムリングとフィンガーと刃出しの3種類があります。
   そのような種類の違いも後でわかるようにしたいが同じ刃組というグループには
   入れておきたい」
  「設備停止マスタから、時間を切り離して、設備停止時間マスタに分割し…
   そうした方が集計の時にすっきり集計しやすくなる」

固定するのは5つ:
  1. **3階層が成り立つ**——サブは`[停止理由ID]`で親を指し、
     **親が違えば同じ名前のサブが両立する**（「刃組待ち>刃出し」と
     「段取り待ち>刃出し」は別物）。親の無いIDでは登録できない。
  2. **削除は論理削除で、同じ名前を入れ直すと元の行が戻る**
     （設備停止マスタと同じ挙動。IDが増え続けない）。
  3. **既定の分は「サブ → 親 → 無し」の3段**（`stop_default_minutes`の
     1箇所が答える）。サブの標準所要分が空なら親の値が出る。
  4. 時間マスタは**種が入り、0以下と重複を断り、分の小さい順**で返る。
  5. **スライダーの範囲は選択肢そのものから**作る（別の設定値にしない）。
     選択肢が1件以下なら`None`＝画面はスライダーを出さない。
サーバーは要らない（1段目・§9.337）。

**書く側（登録・改名・既定の印・論理削除・複製）は Rust（§9.750）** なので、ここでは表へ素の SQL で行を置き、
**読む側**（`stop_*_rows`・既定の答え）だけを見る。予定へ入れる写しと親探しは Rust の`plan_spec.rs`の単体試験（§9.792）。書く側は HTTP を通す`test_stopmaster.py`が見張る。
"""
import sys
import tempfile
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
sys.path.insert(0, str(ROOT))

import os as _os  # noqa: E402
_os.environ.setdefault('WAVELOG_CORE_URL', 'http://127.0.0.1:5029')  # 予定の行を書く口は Rust（§9.732）
from backend.db_access import connect, cols                    # noqa: E402
from backend.repositories import schedule_repo as sr           # noqa: E402
sys.path.insert(0, str(ROOT / 'tests' / 'lib'))
import stop_read_oracle as so                                  # noqa: E402  画面へ答える読み方の凍結した Python 版（製品は Rust・§9.781）

R = []


def rec(name, ok, detail=''):
    R.append((name, ok))
    print(('PASS: ' if ok else 'FAIL: ') + name + (f' -- {detail}' if detail else ''))


def fresh():
    return connect(Path(tempfile.mkdtemp()) / 'm.sqlite3', False, 'sqlite')


def refused(fn):
    """断られたか。**理由の文字も返す**——「別の理由で止まった」を
    「断れた」と数えないため（§9.387の追補）。"""
    try:
        fn()
    except ValueError as e:
        return True, str(e)
    except Exception as e:                                      # noqa: BLE001 何で落ちたかを出す
        return False, f'ValueError以外: {type(e).__name__}: {e}'
    return False, '通ってしまった'


# ---------------------------------------------------------------------------
# 表と行の置き方（書き手は Rust・§9.750。ここは読む側の材料を素の SQL で置くだけ）
# ---------------------------------------------------------------------------
def make_tables(c):
    c.execute('CREATE TABLE [設備停止マスタ] ([停止理由ID] INTEGER PRIMARY KEY AUTOINCREMENT, [設備名] TEXT, [分類] TEXT, [名称] TEXT, '
              '[標準所要分] REAL, [色キー] TEXT, [連携機能] TEXT, [表示順] INTEGER, [有効] INTEGER, '
              '[登録者ID] TEXT, [更新者ID] TEXT, [登録日時] DATETIME, [更新日時] DATETIME)')
    c.execute('CREATE TABLE [設備停止サブカテゴリマスタ] ([サブカテゴリID] INTEGER PRIMARY KEY AUTOINCREMENT, [停止理由ID] INTEGER, '
              '[親サブカテゴリID] INTEGER, [名称] TEXT, [標準所要分] REAL, [表示順] INTEGER, [有効] INTEGER, [既定] INTEGER, '
              '[登録者ID] TEXT, [更新者ID] TEXT, [登録日時] DATETIME, [更新日時] DATETIME)')
    c.commit()


def reason(c, eq, name, minutes=None, cat='待ち'):
    cur = c.execute('INSERT INTO [設備停止マスタ] ([設備名],[分類],[名称],[標準所要分],[表示順],[有効]) VALUES (?,?,?,?,?,-1)',
                    [eq, cat, name, minutes, 10])
    c.commit()
    return cur.lastrowid


def sub(c, rid, name, minutes=None, parent=0, default=0, live=-1):
    n = c.execute('SELECT COUNT(*) FROM [設備停止サブカテゴリマスタ]').fetchone()[0]
    cur = c.execute('INSERT INTO [設備停止サブカテゴリマスタ] ([停止理由ID],[親サブカテゴリID],[名称],[標準所要分],[表示順],[有効],[既定]) '
                    'VALUES (?,?,?,?,?,?,?)', [rid, parent, name, minutes, (n + 1) * 10, live, default])
    c.commit()
    return cur.lastrowid


def setf(c, table, key, kid, col, val):
    c.execute(f'UPDATE [{table}] SET [{col}]=? WHERE [{key}]=?', [val, kid])
    c.commit()


c = fresh()
rec('表が無いあいだ読む側は空で答える（作らない・§9.750）',
    so.stop_sub_rows(c) == [] and sr.stop_reason_rows(c) == [] and so.stop_sub_counts(c) == {}
    and so.stop_default_sub(c, 1) is None and so.stop_default_minutes(c, 1) is None)
rec('分類は種の行を返す（IDは無い）', [r[1] for r in so.stop_category_rows(c)][:4] == ['保全', '段取り', '待ち', '突発']
    and all(r[0] is None for r in so.stop_category_rows(c)), [r[1] for r in so.stop_category_rows(c)])
make_tables(c)
have = set(cols(c, '設備停止サブカテゴリマスタ'))
rec('サブカテゴリの表に必要な列がある',
    {'サブカテゴリID', '停止理由ID', '名称', '標準所要分', '表示順', '有効', '親サブカテゴリID', '既定'} <= have, sorted(have))

blade = reason(c, 'テスト設備A', '刃組待ち', 60)
setup = reason(c, 'テスト設備A', '段取り待ち', 30)
s_ring = sub(c, blade, 'ゴムリング')
s_fing = sub(c, blade, 'フィンガー')
s_out = sub(c, blade, '刃出し', 90)
s_out2 = sub(c, setup, '刃出し')

rec('同じ親の3件が並ぶ（刃組待ちの内訳）',
    [r[2] for r in so.stop_sub_rows(c, blade)] == ['ゴムリング', 'フィンガー', '刃出し'], [r[2] for r in so.stop_sub_rows(c, blade)])
rec('親が違えば同じ名前が両立する（刃出しが2件・別ID）', s_out != s_out2 and len(so.stop_sub_rows(c)) == 4)
rec('内訳の件数を親ごとに数えられる（一覧が1度で見分けられる）', so.stop_sub_counts(c) == {blade: 3, setup: 1}, so.stop_sub_counts(c))

# 2段目（§9.390）
k_ring = sub(c, blade, '交換', parent=s_ring)
k_fing = sub(c, blade, '交換', parent=s_fing)
order = [(r[2], int(r[8] or 0)) for r in so.stop_sub_rows(c, blade)]
rec('並びは「親 → その子」（画面が木を組み直さずに描ける）',
    order.index(('交換', s_ring)) == order.index(('ゴムリング', 0)) + 1, order)
rec('1段目だけを数える（3件のまま。2段目を足しても増えない）', so.stop_sub_counts(c) == {blade: 3, setup: 1}, so.stop_sub_counts(c))
# 消した行（論理削除＝有効0）は一覧から外れるが、読めば出る（予定が指している名前を出すため）
setf(c, '設備停止サブカテゴリマスタ', 'サブカテゴリID', s_fing, '有効', 0)
setf(c, '設備停止サブカテゴリマスタ', 'サブカテゴリID', k_fing, '有効', 0)
rec('消したサブは一覧から外れる', [r[2] for r in so.stop_sub_rows(c, blade)] == ['ゴムリング', '交換', '刃出し'],
    [r[2] for r in so.stop_sub_rows(c, blade)])
rec('消した行も stop_sub_row では読める', (so.stop_sub_row(c, s_fing) or [None] * 6)[2] == 'フィンガー')
setf(c, '設備停止サブカテゴリマスタ', 'サブカテゴリID', s_fing, '有効', -1)
setf(c, '設備停止サブカテゴリマスタ', 'サブカテゴリID', k_ring, '有効', 0)

# 既定の内訳（§9.397）
rec('2件以上あって印が無ければ既定なし（推測で選ばない）', so.stop_default_sub(c, blade) is None, so.stop_default_sub(c, blade))
rec('1件しかなければ印が無くてもそれが既定', so.stop_default_sub(c, setup) == s_out2, so.stop_default_sub(c, setup))
setf(c, '設備停止サブカテゴリマスタ', 'サブカテゴリID', s_out, '既定', 1)
rec('印を付ければ2件以上でもそれが既定', so.stop_default_sub(c, blade) == s_out, so.stop_default_sub(c, blade))
setf(c, '設備停止サブカテゴリマスタ', 'サブカテゴリID', s_out, '既定', 0)
setf(c, '設備停止サブカテゴリマスタ', 'サブカテゴリID', s_ring, '既定', 1)
rec('印は1つ（読む側はその行を返す）', so.stop_default_sub(c, blade) == s_ring, so.stop_default_sub(c, blade))
kid_a = sub(c, blade, '交換2', parent=s_ring)
kid_b = sub(c, blade, '増し締め', parent=s_ring, default=1)
rec('2段目の既定は親ごとに持てる', so.stop_default_sub(c, blade, s_ring) == kid_b, so.stop_default_sub(c, blade, s_ring))
m = so.stop_default_sub_map(c)
rec('まとめて答える表も同じ答えを返す（画面が数え直さない）',
    m.get('%d:%d' % (blade, s_ring)) == kid_b and m.get('%d:0' % blade) == s_ring and m.get('%d:0' % setup) == s_out2, m)
setf(c, '設備停止サブカテゴリマスタ', 'サブカテゴリID', s_ring, '既定', 0)
setf(c, '設備停止サブカテゴリマスタ', 'サブカテゴリID', kid_a, '有効', 0)
setf(c, '設備停止サブカテゴリマスタ', 'サブカテゴリID', kid_b, '有効', 0)

# ---------------------------------------------------------------------------
# 3. 既定の分は「サブ → 親 → 無し」の3段
# ---------------------------------------------------------------------------
rec('サブに標準所要分があればそれ', so.stop_default_minutes(c, blade, s_out) == 90.0, so.stop_default_minutes(c, blade, s_out))
deep_a = sub(c, blade, '粗出し', 45, parent=s_out)
deep_b = sub(c, blade, '仕上げ', parent=s_out)
rec('2段目に値があればそれ', so.stop_default_minutes(c, blade, deep_a) == 45.0)
rec('2段目が空なら1段目（90分）', so.stop_default_minutes(c, blade, deep_b) == 90.0)
rec('サブが空欄なら親の標準所要分', so.stop_default_minutes(c, blade, s_ring) == 60.0)
rec('サブを選んでいなければ親の標準所要分', so.stop_default_minutes(c, blade) == 60.0)
none_id = reason(c, 'テスト設備A', '未設定の停止')
rec('どちらも空なら None（0にしない）', so.stop_default_minutes(c, none_id) is None)

# ---------------------------------------------------------------------------
# 4-5. 時間マスタとスライダー
# ---------------------------------------------------------------------------
vals = so.stop_minutes_values(c)
rec('種が入っている（よくある刻み）', vals == [float(m) for m in so.STOP_MINUTES_SEEDS], vals)

# 表を作る・書くのは Rust（§9.749）。書く側（0以下と重複を断る・論理削除）は HTTP を通す`test_stopmin`が見張る。
# ここは**読む側**——表がまだ無いあいだも種の値を（読み取り専用で）返し、分の小さい順で、スライダーは選択肢から作る。
rec('表が無いあいだも種を返す（IDは無い・書込で本物になる）', all(r[0] is None for r in so.stop_minutes_rows(c)))
sl = so.stop_minutes_slider(c)
rec('スライダーの範囲は選択肢そのもの（最小〜最大）',
    sl and sl['min'] == min(so.stop_minutes_values(c)) and sl['max'] == max(so.stop_minutes_values(c))
    and sl['step'] == float(so.STOP_MINUTES_STEP), sl)
rec('分の小さい順に返る（表示順で並べ替えさせない）',
    so.stop_minutes_values(c) == sorted(so.stop_minutes_values(c)), so.stop_minutes_values(c))

bad = sum(1 for _n, ok in R if not ok)
print(f'\n{len(R) - bad} PASS / {bad} FAIL')
sys.exit(1 if bad else 0)
