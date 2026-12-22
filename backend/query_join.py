"""query_join.py: 完了突合の定義と、当たった行の読み方（§9.193・§9.365）。

一覧に列を足す結合（どれが効くか・行に当てる・まとめ）と、保存する前の下見は Rust（`desktop/core/src/query_join.rs`・
`join_master.rs`・§9.658・§9.786）。ここに残るのは、予定の行を書く側（`schedule_calc`・`actual_match`・`actual_keep`）が
まだ Python で使う分だけ:

  ① 完了突合の定義     `finish_definitions()`（クエリ結合マスタの用途「完了突合」の行）
  ② 当たった行の読み方 `start_time_of()`・`finish_time_of()`・`take_columns()`（作業時間と、予定へ残す値）

**判定を画面へ写さないこと**（§9.163）。
"""
import unicodedata
from datetime import datetime

from .db_access import DBS, WORK_DB_KEY, connect
from .logging_setup import app_logger
from . import source_capability
from .repositories.master_repo import take_of
from .quiet import quiet


# 用途の名前（語彙と説明は Rust の`join_master.rs`・§9.786）。
PURPOSE_FINISH = '完了突合'
norm_name = source_capability.norm_name


def norm_value(v):
 """突合キーの値。全角/半角・前後空白のゆれを吸収する（CLAUDE.md「フィールド名」）。"""
 return unicodedata.normalize('NFKC', str(v if v is not None else '')).strip()


# 既定の結合を解除する印（パス設定マスタ。'off'＝使わない）。**既定は on**
# ——今まで何も設定せずに品質列が出ていた現場の見え方を変えない。
# 解除しても**エラーにはしない**（利用者の指示「該当する列データがないときには
# 品質情報のデータが検索・表示されないというだけでエラーなく使えるように」）:
# 列が足されなくなるだけで、その列を参照していた設定（列レイアウト・フィルタ）は
# 「無い列」として静かに落ちる。
BUILTIN_QUALITY_SWITCH_KEY = 'builtin_quality_join'


# ---- 定義を読む --------------------------------------------------------
def all_definitions():
 """マスタに保存されている有効な結合。読めなければ空（予定は今までどおり出す）。"""
 try:
  from .repositories import master_repo as mr
  with connect(DBS['MASTER']['path'], True) as c:
   return mr.query_joins(c)
 except Exception as e:
  app_logger().warning('クエリ結合マスタを読めませんでした: %s', e)
  return []


# ---- 完了日時 ----------------------------------------------------------
# 相手の列に入っている「作業日時」は、現場のデータでは書式がそろわない
# （SQLiteのTEXT・DATETIME・`2026/09/01`・`2026-09-01 13:45`）。**読めた形だけ
# 使い、読めなければ「時刻不明」として空を返す**——推測で日時を作ると、
# さかのぼりが実際の作業と違う日で切れる（利用者の指示: 読めないものは
# 完了にはするが、さかのぼりでは常に出す）。
_DATE_FORMATS = ('%Y/%m/%d %H:%M:%S', '%Y/%m/%d %H:%M', '%Y/%m/%d',
                 '%Y-%m-%d %H:%M:%S', '%Y-%m-%d %H:%M', '%Y-%m-%d',
                 '%Y%m%d%H%M%S', '%Y%m%d')


def parse_finish_time(v):
    """完了日時をISO文字列へ。読めなければ空文字（§9.365）。"""
    if v in (None, ''):
        return ''
    if isinstance(v, datetime):
        return v.isoformat()
    t = unicodedata.normalize('NFKC', str(v)).strip()
    if not t:
        return ''
    try:
        dt = datetime.fromisoformat(t)
        return (dt.astimezone().replace(tzinfo=None) if dt.tzinfo else dt).isoformat()
    except Exception as _e:
        quiet('ISOとしては読めない（別の書式で試す）', _e)
    for f in _DATE_FORMATS:
        try:
            return datetime.strptime(t, f).isoformat()
        except Exception as _e:
            quiet('この書式では読めない（次の書式で試す）', _e)
    return ''


def take_columns(d, row):
    """当たった行から**持ち帰る値**を選ぶ（§9.365、利用者の指示「結合後に、
    どのデータを使えるようにするか…も選べるように」）。

    選び方は`take_of()`の1箇所（§9.605）: `times`＝開始・終了の列だけ／`some`＝選んだ列と開始・終了の列
    （作業時間に使う列は外せない）／`all`＝相手の全列。`prefix`があれば必ず付ける——付いたり付かなかったり
    すると、列名が鍵の設定（列レイアウトマスタ）がその都度はずれる（§9.193と同じ理由）。"""
    want = _take_names(d)
    pref = str((d or {}).get('prefix') or '')
    out = {}
    for name, v in (row or {}).items():
        if (want is not None and norm_name(name) not in want) or name == _EQUIP_TAG:
            continue
        out[(pref + name) if pref else name] = v
    return out


def _time_columns(d):
    """作業時間に使う列（開始・終了）。選ばれていなければ入れない。"""
    return [c for c in ((d or {}).get('startColumn'), (d or {}).get('finishColumn')) if str(c or '').strip()]


def _take_names(d):
    """持ち帰る列の名前（正規化した集合）。None＝全列。"""
    d = d or {}
    cols = list(d.get('columns') or [])
    take = take_of(d.get('take'), cols)
    if take == 'all':
        return None
    names = _time_columns(d) + (cols if take == 'some' else [])
    return {norm_name(n) for n in names}


def _time_of(row, col):
    """当たった行の、その列の日時をISOへ。列が未指定・空・読めない書式なら空文字。"""
    col = str(col or '').strip()
    if not col or not isinstance(row, dict):
        return ''
    v = row.get(col)
    if v in (None, ''):
        hit = _resolve_key_column(list(row.keys()), col)
        v = row.get(hit) if hit else None
    return parse_finish_time(v)


def start_time_of(d, row):
    """当たった行の「開始日時」（§9.595、利用者の指示「BOX実績_作業開始_日付…を使って
    作業時間を登録し」）。読み方は完了日時と同じ1本（`_time_of`）。"""
    return _time_of(row, (d or {}).get('startColumn'))


def finish_time_of(d, row):
    """当たった行の「完了日時」（§9.365）。列が未指定・空・読めない書式なら
    空文字——**推測しない**。呼ぶ側は完了にはするが、時刻不明として扱う。"""
    return _time_of(row, (d or {}).get('finishColumn'))


# ---- 完了突合の定義(§9.365・§9.367) ------------------------------------
# **既定の1件は持たない**（§9.367、利用者の指摘「固定されてしまい実績の
# クエリが修正できません」）。§9.365では`データソースマスタ[突合キー]`から
# 名乗る「保存されていない1件」を置いたが、保存されていないものは**編集も
# 削除もできない**——複製してからしか直せず、しかも複製した瞬間に元が
# 「効いていない」に変わる、という分かりにくい形になっていた。
#
# **登録された行だけが効く。** 1件も無ければ実績としての変換はしない
# （利用者の言葉「データがなければ実績としての変換はしない。というだけで
# 今まで通り」）。今までの設定は**一度きりの移行**で普通の1行になるので
# （`master_repo.migrate_finish_join()`）、そのあとは他の結合と同じように
# 編集・複製・削除できる。
_BUILTIN_FINISH_REMOVED = True


def finish_definitions():
 """「仕掛から消えたロットを探す」結合を、当てる順に返す（§9.365・§9.367）。

 **対象（左）は役割「仕掛」のデータソースだけ。** 予定が持っている明細は
 投入した時点の仕掛行の写しなので、左のキーはその列名で引ける。

 **1件も無ければ空を返す**——実績としての変換をしないだけで、予定は
 今までどおり出る。"""
 return [d for d in all_definitions()
         if str(d.get('purpose') or '') == PURPOSE_FINISH
         and (not WORK_DB_KEY or d.get('left') == WORK_DB_KEY)]


def finish_column_names(defs=None):
 """完了突合が**持ち帰る列の名前**（§9.365、利用者の指示「結合後に、どの
 データを使えるようにするか…も選べるように」）。

 作業スケジュール表の内容欄の候補に足すためのもの。**取り込む列を指定して
 いる定義だけ**を答える——「相手の全列」の定義は相手を読まないと名前が
 分からないので、そちらは当たった行から拾う（読むのは1回でも、予定を開く
 たびに相手を全件走査することになる）。"""
 out = []
 for d in (defs if defs is not None else finish_definitions()):
  pref = str(d.get('prefix') or '')
  if take_of(d.get('take'), d.get('columns')) == 'all':
   continue
  # 開始・終了の列はいつも持ち帰る（§9.605）。
  for c in _time_columns(d) + [c for c in (d.get('columns') or []) if c not in _time_columns(d)]:
   name = (pref + c) if pref else c
   if name not in out:
    out.append(name)
 return out


def _resolve_key_column(columns, name):
 """列名を引く。完全一致 → ゆれ吸収。"""
 if name in columns:
  return name
 return {norm_name(c): c for c in columns}.get(norm_name(name)) or None


# 下見で読んだ行に「どの設備のファイルか」を添える印（列名とぶつからない字）。持ち帰る値には入れない。
_EQUIP_TAG = '\0設備'
