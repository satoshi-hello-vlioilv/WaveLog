"""tables.py: 汎用DB一覧API — 接続診断・結合の下見・Excel出力（一覧の行そのものは Rust の `tableview.rs`・§9.659）。

app.pyから移設(Phase 3)。接続先は全てSQLite(Access接続は廃止)。

SQL方言について: 検索・フィルタで使うCStr()はAccess方言のSQL関数で
SQLiteには無いため、sqlite_io.connect()がユーザー定義関数として登録して
吸収している。数値範囲フィルタ(gt/gte/lt/lte)は`NumOf()`（§9.581・`sort_order.num_of()`
と同じ読み方）で読み、パラメータ側もPythonで数値化してから渡す（SQLiteは値の
ストレージクラス優先で比較するので、文字列パラメータだと常に不成立になる）。
"""
import io, time
from flask import Blueprint, request, jsonify, send_file
from .body import body, flag, any_

from .. import query_join
from .. import db_mirror
from .. import xlsx_io
from ..db_access import (DBS, connect, tables, cfg, WORK_DB_KEY)
from ..logging_setup import app_logger
from ..errors import os_error_hint

bp=Blueprint('tables',__name__)

# ========================================================================
# 結合(§9.193): 別のデータソースの列を、突合キーで一覧へ足す。
# 判定と実処理は backend/query_join.py の1箇所が持つ——ここに書き写すと、
# 「画面の言うことと実際の挙動が食い違う」形の壊れ方になる(§9.163)。
# 以前ここにあった品質データ結合(`_join_quality_data`)は、保存されない
# 既定の1件の定義として同じエンジンへ移した。
# ========================================================================


def _error_hint(e):
 """画面へ出す一言の手がかり。原因の切り分けを現地でできるようにする。
    文面は backend/errors.py が全経路ぶんを持っているので、そこから借りる
    (同じ現象に2種類の説明が出ると、どちらが正しいのか分からなくなる)。"""
 hint=os_error_hint(e)
 if isinstance(e,FileNotFoundError):
  return 'マスタ管理 > パス設定 で指定したファイルが見つかりません。パスを確認し、サーバーを再起動してください。'
 return hint

@bp.get('/api/db-diagnose')
def api_db_diagnose():
 """DBを開くまでの各段階を順に試して、どこで失敗するかを返す(§9.75)。

 別端末でだけ起きる接続不良は、エラーメッセージだけでは
 「パスの解決」「存在確認(os.stat)」「実際の接続」のどれで転んだのか
 分からない。ブラウザでこのURLを開けば、その端末で1つずつ確かめられる。
 読むだけで、設定は一切変更しない。"""
 k=request.args.get('db','') or WORK_DB_KEY or 'MASTER'
 out={'db':k,'steps':[]}
 def step(name,fn):
  try:
   out['steps'].append({'name':name,'ok':True,'value':str(fn())})
   return True
  except Exception as ex:
   out['steps'].append({'name':name,'ok':False,
                        'error':f'{type(ex).__name__}: {ex}',
                        'winerror':getattr(ex,'winerror',None)})
   return False
 try:
  cf=cfg(k)
 except Exception as ex:
  out['steps'].append({'name':'DB名の解決','ok':False,'error':str(ex)})
  return jsonify(out),200
 path=cf['path']
 out['path']=str(path)
 out['is_absolute']=path.is_absolute()
 out['is_unc']=str(path).startswith('\\\\')
 step('親フォルダの存在確認 (Path.exists)',lambda:path.parent.exists())
 step('ファイルの存在確認 (Path.exists / os.stat)',lambda:path.exists())
 step('サイズ・更新時刻 (Path.stat)',lambda:path.stat().st_size)
 step('パスの正規化 (Path.resolve)',lambda:path.resolve())
 step('読み取りで1バイト開く (open)',lambda:open(path,'rb').read(1) and 'OK')
 uri=[None]
 def build_uri():
  from ..db_access import _sqlite_ro_uri
  uri[0]=_sqlite_ro_uri(path);return uri[0]
 step('接続URIの組み立て',build_uri)
 def open_db():
  with connect(path,cf['role']=='readonly') as c:
   return f"テーブル{len(tables(c))}件"
 step('SQLiteへ接続してテーブル一覧を取得',open_db)
 out['ok']=all(s.get('ok') for s in out['steps'])
 # 診断できる接続先の一覧も返す。画面(ログ・診断)がここから選択肢を作るので、
 # **データソースを増やしても画面を直さなくてよい**(決め打ちにしない)。
 out['targets']=[{'key':key,'label':(d.get('label') or key),'role':d.get('role','')}
                 for key,d in DBS.items()]
 return jsonify(out),200

# GET /api/db-mirror と GET /api/db-mirror/source は Rust が答える（desktop/core/src/mirror.rs・§9.651）。
# 状態は Python の写す係が書く `_mirror_state.json`（db_mirror.publish）から読む。

@bp.post('/api/db-mirror/refresh')
def api_db_mirror_refresh():
 """今すぐ確かめ、元が変わっていれば写し直す(一覧の「再読込」から呼ぶ)。`wait`なら終えるまで待って
 結果を返す（画面はそれを字で言う・§9.463）。**変わっていない元は写し直さない**（§9.582・
 docs/SHARED_READ.md の R2。以前は`force`で必ず写し直しており、押す人・端末が増えるほど共有を
 時刻を選ばずに開いて、DataRelay の置き換えとぶつかる見込みを上げていた）。"""
 x=body({'wait': flag}, silent=True, strict=True)
 if x.flag('wait'):
  return jsonify(ok=True,mode=db_mirror.update_mode(),
                 results=db_mirror.refresh_all())
 db_mirror.wake()
 return jsonify(ok=True,queued=True)

@bp.get('/api/query-join/keys')
def api_query_join_keys():
 """この一覧に効く結合が、**どの列の値を必要としているか**(§9.193)。

 スケジュール表は行ごとに200列のスナップショットを持っているが、突合に
 要るのはそのうち数列。全部を送りつけると、50行で数MBを往復することに
 なる。要る列名を先に聞いてから、その列だけ送る。"""
 k=request.args.get('db','') or (WORK_DB_KEY or '')
 t=request.args.get('table','')
 if not k:return jsonify(ok=True,keys=[],joins=[])
 # `for=schedule`＝作業スケジュール表からの問い合わせ(§9.365)。**「スケジュールでも
 # 使う」に印の付いた結合だけ**を返す（保存されているのは「使わない」側なので、
 # 設定を触っていない行は今までどおり効く）。
 for_schedule=request.args.get('for')=='schedule'
 try:
  defs=query_join.definitions_for(k,t,include_builtin=request.args.get('builtin')!='0',
                                  for_schedule=for_schedule)
  keys=query_join.unique_columns([kk['left'] for d in defs for kk in (d.get('keys') or [])])
  return jsonify(ok=True,db=k,table=t,keys=keys,
                 joins=[{'name':d.get('name'),'right':d.get('right'),
                         'builtin':bool(d.get('builtin'))} for d in defs])
 except Exception as e:
  app_logger().warning('/api/query-join/keys db=%s で失敗しました: %s',k,e)
  return jsonify(ok=True,keys=[],joins=[],error=str(e))

@bp.post('/api/query-join/resolve')
def api_query_join_resolve():
 """渡した鍵の値に、登録済みの結合を当てて**足される列だけ**を返す(§9.193)。

 スケジュール表がこれを使う。タイムラインの行が持っているのは投入した時点の
 仕掛データ(detail)なので、**結合の相手は今の値**で引き直したい——予定は
 スナップショットでよいが、品質や在庫のように後から確定する値は、投入時点に
 まだ無い。一覧と同じ定義・同じエンジンを通すので、**一覧に出る列と
 スケジュール表に出る列が食い違わない**。

 読むだけ(_READ_ONLY_POST_ENDPOINTSで全モードから通す)。"""
 x=body({'db': str, 'table': str, 'rows': any_, 'builtin': any_, 'for': str}, silent=True)
 k=x.text('db');t=x.text('table')
 rows=x.get('rows')
 if not isinstance(rows,list):return jsonify(error='rowsは配列で送ってください。'),400
 rows=[r if isinstance(r,dict) else {} for r in rows[:2000]]
 if not k:
  from ..db_access import WORK_DB_KEY as _wk
  k=_wk or ''
 if not k:return jsonify(error='役割「仕掛」のデータソースが決まっていません。'),400
 try:
  defs=query_join.definitions_for(k,t,include_builtin=x.get('builtin') is not False,
                                  for_schedule=x.text('for')=='schedule')
  if not defs:
   return jsonify(ok=True,db=k,table=t,joins=[],columns=[],values=[{} for _ in rows])
  base=[str(c) for c in query_join.unique_columns([c for r in rows for c in r.keys()])]
  _cols,merged,infos=query_join.apply_joins(k,t,base,rows,defs)
  added=query_join.unique_columns([n for i in infos for n in (i.get('addedColumnNames') or [])])
  # **足された列だけ**を返す(元の値は依頼元が持っている)。運ぶ量を減らすのと、
  # 受け取った側が「これは結合で来た値」と見分けられるようにするため。
  values=[{n:m.get(n) for n in added if m.get(n) not in (None,'')} for m in merged]
  return jsonify(ok=True,db=k,table=t,joins=infos,columns=added,values=values,
                 summary=query_join.summarize(infos))
 except Exception as e:
  app_logger().warning('/api/query-join/resolve db=%s で失敗しました: %s',k,e)
  return jsonify(error=str(e)),500

@bp.post('/api/table/export-xlsx')
def api_table_export_xlsx():
 """一覧を Excel に書き出す（§9.591）。**値は画面が見えている形で渡す**（書式・読み替え・式の列は画面の答え）。
 書くのは`xlsx_io.write_sheet()`の1箇所。数で来た値は数のセル、字は字のセル（数にしてよいかは画面の`exportCell()`が決める）。"""
 x=body({'name':str,'sheet':str,'header':any_,'rows':any_,'widths':any_})
 header=[str(h) for h in (x.get('header') or [])]
 rows=[list(r) for r in (x.get('rows') or []) if isinstance(r,list)]
 widths=[w if isinstance(w,(int,float)) else None for w in (x.get('widths') or [])] or None
 try:data=xlsx_io.write_sheet(header,rows,widths=widths,sheet_name=x.get('sheet') or '一覧')
 except xlsx_io.XlsxError as e:return jsonify(error=str(e)),400
 stamp=time.strftime('%Y%m%d-%H%M')
 stem=''.join('_' if ch in '\\/:*?"<>|' else ch for ch in (x.get('name') or '一覧')).strip() or '一覧'
 return send_file(io.BytesIO(data),as_attachment=True,download_name=f'{stem}_{stamp}.xlsx',
                  mimetype='application/vnd.openxmlformats-officedocument.spreadsheetml.sheet')
