"""list_read_oracle.py: 一覧の見せ方とフィルタを**読む側の Python 版の写し**（§9.780・凍結）。

読む側は Rust の`desktop/core/src/list_read.rs`の1か所へ移した（本番の Python からは消してある）。この写しは、書き手の写し
（`column_layout_oracle.py`・`column_prefs_oracle.py`・`filter_preset_oracle.py`・`list_prefs_oracle.py`・`schedule_display_oracle.py`）が
答えを作るのと、保存の仕方を固定する`test_colscope.py`・`test_displayrule.py`が使う。Python 側を消す段（P7）で一緒に消す。
"""
import json

from backend.db_access import tables
from backend.textnorm import normalize_equipment_name
from backend.quiet import quiet

FILTER_PRESET_TABLE='フィルタプリセットマスタ'

# ---- 並べ替えの決まり・書式・揃え・配置の整え方（消した Python 版の写し・§9.799） ----
KINDS=('empty','num','date','text')

def normalize_spec(x):
 """保存された/画面から来た並べ替え設定を正す。**何も指定が無ければNone**
    （＝今までどおりSQLのORDER BY。既定の挙動を変えない）。"""
 if x in (None,'',{}):return None
 if isinstance(x,str):
  try:x=json.loads(x)
  except (TypeError,ValueError):return None
 if not isinstance(x,dict):return None
 buckets=[]
 for k in (x.get('buckets') or []):
  k=str(k or '').strip()
  if k in KINDS and k not in buckets:buckets.append(k)
 if buckets:
  # 書き漏らした塊は末尾へ(既定の順で)。落とすと行が消えたように見える。
  buckets+=[k for k in KINDS if k not in buckets]
 on='display' if str(x.get('on') or '')=='display' else 'raw'
 natural=bool(x.get('natural'))
 if not buckets and on=='raw' and not natural:return None
 return {'buckets':buckets,'on':on,'natural':natural}


def spec_json(spec):
 """マスタへ入れる文字列。指定なしは空文字（行を汚さない）。"""
 spec=normalize_spec(spec)
 return json.dumps(spec,ensure_ascii=False,sort_keys=True) if spec else ''

# ---- 書式(§9.88 段3) ----------------------------------------------------
# 値を「どう整形して見せるか」。**保存するのは指定だけ**で、整形そのものは
# 画面側が行う(サーバーは生の値を返す。並べ替えや絞り込みは生の値で効く
# ままにしたいので、整形をサーバーへ持ち込まない)。
FORMAT_KINDS=('','number','datetime','text')

def normalize_format(raw):
 """保存できる書式指定へ整える。何も指定が無ければNone(=そのまま表示)。"""
 if not isinstance(raw,dict):return None
 kind=str(raw.get('kind') or '').strip()
 if kind not in FORMAT_KINDS:kind=''
 pattern=str(raw.get('pattern') or '').strip()[:60]
 try:decimals=int(raw.get('decimals')) if raw.get('decimals') not in (None,'') else None
 except (TypeError,ValueError):decimals=None
 if decimals is not None:decimals=max(0,min(6,decimals))
 thousands=bool(raw.get('thousands'))
 prefix=str(raw.get('prefix') or '')[:8]
 suffix=str(raw.get('suffix') or '')[:8]
 if not kind and not pattern and decimals is None and not thousands and not prefix and not suffix:
  return None
 return {'kind':kind,'pattern':pattern,'decimals':decimals,
         'thousands':thousands,'prefix':prefix,'suffix':suffix}


# ---- 揃え(§9.239 ④、利用者の指示) ------------------------------------
# 「数値は右詰め、文字列は左詰めなど自動で書式に合わせた設定になりますが、
#  手動での任意変更もできるようにしてください。また、カラムの文字列は
#  データとは別で中央位置をデフォルトにして、データの位置に追従するか、
#  別で設定するか選べるようにしてください」。
#
# **2つの値を別々に持つ**——値の揃えと見出しの揃えは「別のもの」だと
# 利用者が明示している。1つにまとめると「見出しだけ中央」が表現できない。
#  値  : ''=自動(書式が数値なら右・それ以外は左) / left / center / right
#  見出し: ''=既定(中央) / follow(値に追従) / left / center / right
# **既定を空文字で表す**のは他の設定と同じ約束（列を足しても既存行が
# 勝手に変わらない）。解決そのものは画面が持つ——サーバーは生の値を返し、
# 整形も揃えも画面側だけで行う（並べ替え・絞り込みを生の値で効かせたまま
# にするため。§9.88 段3と同じ理由）。
VALUE_ALIGNS=('','left','center','right')
HEAD_ALIGNS=('','follow','left','center','right')

def normalize_align(value,head=False):
 """保存できる揃えへ整える。知らない値は''(=既定)へ倒す。"""
 v=str(value or '').strip().lower()
 return v if v in (HEAD_ALIGNS if head else VALUE_ALIGNS) else ''


# 段組の配置（§9.553）。**1件ぶんを「段×横96マス」の盤**に置く——どの段の・何マス目から・何マスぶん。
# 盤の寸法は画面の`WL.recordLayout`（`record-layout.js`の`UNITS`/`LINES`）と同じ値（網`test_recordlayout`が突き合わせる）。
# サーバーは保存する値を盤に収まる形へ整えるために使う。
# §9.577で24→96マスにした（幅を中身から配るため）。配置は何マスの盤で置いたか（`u`）を名乗り、
# **名乗らない配置は24マスの頃の物**として倍へ読み替える（画面の`onBoard()`と同じ決まり）。
PLACE_UNITS=96
PLACE_LINES=4
PLACE_LEGACY_UNITS=24

def normalize_place(value):
 """保存できる配置へ整える。読めない・盤からはみ出す値はNone（＝置いていない・自動で置く）。

 **はみ出しを縮めて救わない**——縮めると利用者が決めていない幅が保存され、
 「置いたとおりに出ない」が黙って起きる。"""
 if isinstance(value,str):
  try:value=json.loads(value) if value.strip() else None
  except ValueError:return None
 if not isinstance(value,dict):return None
 try:
  line=int(value.get('line'));col=int(value.get('col'));span=int(value.get('span'))
  units=int(value.get('u') or PLACE_LEGACY_UNITS)
 except (TypeError,ValueError):return None
 if units<=0 or PLACE_UNITS%units:return None
 col,span=col*(PLACE_UNITS//units),span*(PLACE_UNITS//units)
 if not (1<=line<=PLACE_LINES and 0<=col<PLACE_UNITS and 1<=span<=PLACE_UNITS-col):return None
 return {'line':line,'col':col,'span':span,'u':PLACE_UNITS}

def filter_preset_members(raw):
 """`[メンバーJSON]`→プリセットIDの配列。**壊れていたら空**(＝ふつうの
 条件行として扱う)——例外にすると一覧が丸ごと出なくなる。"""
 try:ids=json.loads(raw or '[]')
 except Exception as _e:quiet('保存された値を読めない（既定で続ける）',_e);return []
 if not isinstance(ids,list):return []
 out=[]
 for v in ids:
  try:
   n=int(v)
  except (TypeError,ValueError):
   continue
  if n not in out:out.append(n)
 return out

def expand_members(members,parts_by_id):
 """組み合わせ（§9.288 ②）のメンバーを条件の並びへ展開する（§9.614）。同じ条件は1つ・消えた部品は飛ばす。"""
 out=[];seen=set()
 for mid in members or []:
  for f in parts_by_id.get(int(mid),[]) or []:
   if not isinstance(f,dict):continue
   k=json.dumps([f.get('column'),f.get('op'),f.get('value')],ensure_ascii=False)
   if k in seen:continue
   seen.add(k);out.append(f)
 return out

def filter_preset_rows(c):
 # **表も列も足さない**（§9.767・作るのは Rust の口）。
 if FILTER_PRESET_TABLE not in tables(c):return []
 cur=c.cursor()
 # 全行取得後にPython側で有効判定する(使用回数の多い順で返す)。
 cur.execute('SELECT [プリセットID],[名称],[対象DB],[対象テーブル],[条件JSON],[使用回数],[最終使用日時],[有効],[更新日時],[更新者ID],[対象モード],[所有者ID],[グループ],[メンバーJSON] FROM [フィルタプリセットマスタ] ORDER BY [使用回数] DESC,[表示順],[名称]')
 rows=[]
 for r in cur.fetchall():
  active=True if r[7] is None else bool(r[7])
  if active and str(r[1] or '').strip():rows.append(r)
 return rows
FILTER_PERSONAL_TABLE='フィルタ個人設定マスタ'

def filter_personal_marks(c,user_id):
 """その人の印。{プリセットID: {'isDefault':bool,'isLocked':bool}}

 **利用者IDが空でも引ける**(その端末の主が誰か分からない場合の受け皿)。
 空を「全員ぶん」と読み替えてはいけない——他人の好みが当たってしまう。"""
 if FILTER_PERSONAL_TABLE not in tables(c):return {}
 uid=str(user_id or '').strip()
 cur=c.cursor()
 cur.execute('SELECT [プリセットID],[既定],[鍵] FROM [フィルタ個人設定マスタ] WHERE [利用者ID]=?',[uid])
 out={}
 for pid,dflt,lock in cur.fetchall():
  if pid is None:continue
  out[int(pid)]={'isDefault':bool(dflt),'isLocked':bool(lock)}
 return out

def filter_personal_has_any(c,user_id):
 """その人の印が1件でもあるか。**一度きりの移行**(端末の控え→その人の印)を
 やってよいかの判定に使う。件数ではなく有無で判定するのは、移行後に全部外した
 人へもう一度移行を仕掛けないため……にはならない(0件に戻る)ので、画面側は
 別に「移行済みの目印」を端末へ残す。ここはサーバー側の安全弁。"""
 if FILTER_PERSONAL_TABLE not in tables(c):return False
 cur=c.cursor()
 cur.execute('SELECT COUNT(*) FROM [フィルタ個人設定マスタ] WHERE [利用者ID]=?',[str(user_id or '').strip()])
 return int((cur.fetchone() or [0])[0] or 0)>0
SCHEDULE_COLUMN_TABLE='スケジュール列表示マスタ'

def schedule_columns_for(c,equipment):
 # 指定設備で選択済みの列名一覧(表示順)。1件も無ければ空リスト
 # (=未設定、呼び出し側で「全列表示」と解釈する)。
 if SCHEDULE_COLUMN_TABLE not in tables(c):return []
 cur=c.cursor()
 cur.execute('SELECT [設備名],[列名] FROM [スケジュール列表示マスタ] ORDER BY [表示順],[ID]')
 target=normalize_equipment_name(equipment)
 return [str(r[1]) for r in cur.fetchall() if target and normalize_equipment_name(r[0])==target]
SCHEDULE_CONTENT_TABLE='スケジュール内容表示マスタ'

def schedule_content_items_for(c,equipment):
 # 指定設備の「内容」欄の項目(表示順)。1件も無ければ空リスト
 # (=未設定、呼び出し側で既定の組み立てへフォールバックする)。
 if SCHEDULE_CONTENT_TABLE not in tables(c):return []
 cur=c.cursor()
 cur.execute('SELECT [設備名],[項目名] FROM [スケジュール内容表示マスタ] ORDER BY [表示順],[ID]')
 target=normalize_equipment_name(equipment)
 return [str(r[1]) for r in cur.fetchall() if target and normalize_equipment_name(r[0])==target]
COLUMN_LAYOUT_TABLE='列レイアウトマスタ'
COLUMN_LAYOUT_SCOPE_TABLE='列レイアウト個人設定マスタ'

def column_layout_is_personal(c,target,user_id):
 """その人がその一覧で個人の設定を使っているか。

 **利用者IDが空なら必ず共通**——空を1つの入れ物として扱うと、IDを名乗れない
 端末どうしが同じ「個人設定」を共有してしまい、共通と区別が付かなくなる
 （フィルタの§9.172は空を受け皿にしてよいが、あれは印であってレイアウト
 そのものではない）。"""
 uid=str(user_id or '').strip();target=str(target or '').strip()
 if not uid or not target:return False
 if COLUMN_LAYOUT_SCOPE_TABLE not in tables(c):return False
 cur=c.cursor()
 cur.execute('SELECT [有効] FROM [列レイアウト個人設定マスタ] WHERE [利用者ID]=? AND [対象]=?',[uid,target])
 row=cur.fetchone()
 return bool(row) and bool(row[0])

def column_layout_owner(c,target,user_id):
 """その読み書きが**どの所有者の行**に当たるかを答える1箇所。

 戻り値は所有者ID（''＝みんなのもの）。読む側・書く側・切り替える側が
 すべてここを通ることで、「画面には個人の並びが出ているのに保存は共通へ
 行く」が構造として作れない。"""
 return str(user_id or '').strip() if column_layout_is_personal(c,target,user_id) else ''
COLUMN_WIDTH_MIN=40
COLUMN_WIDTH_MAX=900

def normalize_column_width(value):
 """保存できる幅へ丸める。数値でなければNone(=既定の幅)。"""
 if value in (None,''):return None
 try:w=int(float(value))
 except (TypeError,ValueError):return None
 return max(COLUMN_WIDTH_MIN,min(COLUMN_WIDTH_MAX,w))

def column_layout_for(c,target,owner=''):
 """{'order':[列名...], 'widths':{列名:幅}, 'hidden':[列名...]}。未設定なら空。

 `owner`は所有者ID（''＝みんなのもの・§9.259）。**誰の行を読むかは
 呼ぶ側が`column_layout_owner()`で決めてから渡す**——ここで利用者IDから
 引き直すと、同じ問いに2通りの答えが生まれる。

 **hiddenは「この対象で隠す列」**。[表示]がNULLの行は表示(既定)として扱う
 ——列を足したときに既存の行が勝手に隠れないようにするため。"""
 empty={'order':[],'widths':{},'hidden':[],'names':{},'formats':{},'rules':{},'formulas':{},
        'locks':[],'sorts':{},'aligns':{},'places':{}}
 if COLUMN_LAYOUT_TABLE not in tables(c):return dict(empty)
 target=str(target or '').strip()
 if not target:return dict(empty)
 have={r[1] for r in c.cursor().execute(f'PRAGMA table_info([{COLUMN_LAYOUT_TABLE}])')}
 col=lambda n:('['+n+']') if n in have else 'NULL'
 cur=c.cursor()
 cur.execute('SELECT [列名],[表示順],[幅],'+col('表示')+','+col('表示名')+','
             +col('書式種別')+','+col('書式パターン')+','+col('小数桁')+','
             +col('桁区切り')+','+col('単位前')+','+col('単位後')+','
             +col('読み替えルール')+','+col('計算式')+','+col('幅固定')+','
             +col('並べ替え')+','+col('値揃え')+','+col('見出し揃え')+','+col('配置')+
             ' FROM [列レイアウトマスタ] WHERE [対象]=? AND '
             +('[所有者ID]=?' if '所有者ID' in have else '?=?')+
             ' ORDER BY [表示順],[ID]',
             [target,str(owner or '')] if '所有者ID' in have else [target,'',''])
 order=[];widths={};hidden=[];names={};formats={};rules={};formulas={};locks=[];sorts={};aligns={};places={}
 for row in cur.fetchall():
  name=str(row[0] or '').strip()
  if not name:continue
  order.append(name)
  if row[2] not in (None,''):widths[name]=int(row[2])
  if row[3] is not None and not bool(row[3]):hidden.append(name)
  label=str(row[4] or '').strip()
  if label:names[name]=label
  f=normalize_format({'kind':row[5],'pattern':row[6],'decimals':row[7],
                      'thousands':row[8],'prefix':row[9],'suffix':row[10]})
  if f:formats[name]=f
  rule=str(row[11] or '').strip()
  if rule:rules[name]=rule
  # **空の式と「計算列ではない」を区別する**（§9.234 ⑥）。以前は空文字を
  # 落としていたため、式を空にして読み替えだけを付けた列が保存の往復で
  # `formulas`から消え、画面は「知らない列」として並びごと落としていた
  # （利用者の報告「他の列のみで構成されたルールを適用しても何も出ない」の
  # 半分がこれ）。NULL＝計算列ではない／''＝式が空の計算列。
  if row[12] is not None:formulas[name]=str(row[12]).strip()
  # 幅固定。**列が無い古いDBではNULL**なので、そのときは固定なしとして扱う。
  if len(row)>13 and row[13] is not None and bool(row[13]):locks.append(name)
  # 並べ替え。**壊れた値は「指定なし」**（設定1つで一覧が開けなくならない）。
  if len(row)>14:
   spec=normalize_spec(row[14])
   if spec:sorts[name]=spec
  # 揃え(§9.239 ④)。**どちらも既定なら持たない**——空の辞書が並ぶと
  # 「触った列」と「触っていない列」が見分けられなくなる。
  if len(row)>16:
   va=normalize_align(row[15]);ha=normalize_align(row[16],True)
   if va or ha:aligns[name]={'data':va,'head':ha}
  # 段組の配置(§9.553)。**壊れた値は「置いていない」**（自動で置く）。
  if len(row)>17:
   pl=normalize_place(row[17])
   if pl:places[name]=pl
 return {'order':order,'widths':widths,'hidden':hidden,'names':names,
         'formats':formats,'rules':rules,'formulas':formulas,'locks':locks,
         'sorts':sorts,'aligns':aligns,'places':places}

def column_layout_targets(c,owner=''):
 """保存されている対象(target)の一覧。**持ち出し・取り込み用**(§9.178)。

 既定は共通ぶんだけ——持ち出しは「みんなの設定」を配るためのものなので、
 誰かの個人設定が混ざると、受け取った側の全員にその人の好みが当たる。

 対象は画面が組み立てる文字列(list:<DB>:<表> / timeline:<設備> / print:<設備> /
 report:<設備> / records:list)で、サーバーは中身を解釈しない。並びは
 名前順——保存順は「最後に触った順」で、人が探すときの手掛かりにならない。"""
 if COLUMN_LAYOUT_TABLE not in tables(c):return []
 cur=c.cursor()
 have={r[1] for r in cur.execute(f'PRAGMA table_info([{COLUMN_LAYOUT_TABLE}])')}
 if '所有者ID' in have:
  cur.execute(f'SELECT DISTINCT [対象] FROM [{COLUMN_LAYOUT_TABLE}] WHERE [所有者ID]=? ORDER BY [対象]',
              [str(owner or '')])
 else:
  cur.execute(f'SELECT DISTINCT [対象] FROM [{COLUMN_LAYOUT_TABLE}] ORDER BY [対象]')
 return [str(r[0] or '').strip() for r in cur.fetchall() if str(r[0] or '').strip()]
COLUMN_PRESET_TABLE='列プリセットマスタ'

def normalize_column_preset(body):
 """保存できる形へ整える。**知らないキーは捨てる**——ファイルから読み込んだ
 ものをそのまま入れると、次の版で意味の変わったキーが紛れ込む。"""
 body=body if isinstance(body,dict) else {}
 order=[str(x).strip() for x in (body.get('order') or []) if str(x or '').strip()]
 seen=set();uniq=[]
 for name in order:
  if name in seen:continue
  seen.add(name);uniq.append(name)
 widths={}
 for k,v in (body.get('widths') or {}).items():
  w=normalize_column_width(v)
  if w is not None:widths[str(k)]=w
 hidden=sorted({str(x).strip() for x in (body.get('hidden') or []) if str(x or '').strip()})
 names={str(k):str(v).strip() for k,v in (body.get('names') or {}).items() if str(v or '').strip()}
 formats={}
 for k,v in (body.get('formats') or {}).items():
  f=normalize_format(v)
  if f:formats[str(k)]=f
 rules={str(k):str(v).strip() for k,v in (body.get('rules') or {}).items() if str(v or '').strip()}
 formulas={str(k):str(v).strip() for k,v in (body.get('formulas') or {}).items() if str(v or '').strip()}
 return {'order':uniq,'widths':widths,'hidden':hidden,'names':names,
         'formats':formats,'rules':rules,'formulas':formulas}

def column_presets(c,target=''):
 if COLUMN_PRESET_TABLE not in tables(c):return []
 target=str(target or '').strip()
 cur=c.cursor()
 if target:
  cur.execute('SELECT [プリセットID],[対象],[名称],[説明],[内容JSON],[更新日時],[更新者ID] '
              'FROM [列プリセットマスタ] WHERE [対象]=? AND ([有効] IS NULL OR [有効]<>0) '
              'ORDER BY [表示順],[名称]',[target])
 else:
  cur.execute('SELECT [プリセットID],[対象],[名称],[説明],[内容JSON],[更新日時],[更新者ID] '
              'FROM [列プリセットマスタ] WHERE ([有効] IS NULL OR [有効]<>0) '
              'ORDER BY [対象],[表示順],[名称]')
 out=[]
 for r in cur.fetchall():
  name=str(r[2] or '').strip()
  if not name:continue
  try:body=json.loads(r[4] or '{}')
  except Exception as _e:quiet('保存された値を読めない（既定で続ける）',_e);body={}
  out.append({'id':r[0],'target':r[1],'name':name,'note':str(r[3] or ''),
              'body':normalize_column_preset(body),
              'updatedAt':r[5],'updatedBy':r[6]})
 return out
SORT_PRESET_TABLE='ソートプリセットマスタ'

def sort_preset_rows(c):
 # **表も列も足さない**（§9.766・作るのは Rust の口。読むだけの接続・共有の写しへ書きに行かない）。
 if SORT_PRESET_TABLE not in tables(c):return []
 cur=c.cursor()
 cur.execute('SELECT [プリセットID],[名称],[対象DB],[対象テーブル],[並びJSON],[使用回数],'
             '[最終使用日時],[有効],[更新日時],[更新者ID],[対象モード] FROM [ソートプリセットマスタ] '
             'ORDER BY [使用回数] DESC,[表示順],[名称]')
 rows=[]
 for r in cur.fetchall():
  active=True if r[7] is None else bool(r[7])
  if active and str(r[1] or '').strip():rows.append(r)
 return rows

def normalize_sort_keys(raw):
 """保存・適用できる形へ整える。列名が空のものは捨てる。
 同じ列を2回指定しても後勝ちにはせず**先勝ち**で1回だけ残す
 (SQLのORDER BYで同じ列を並べても2つ目に意味が無いため)。"""
 out=[];seen=set()
 for item in (raw or []):
  if isinstance(item,str):item={'column':item}
  if not isinstance(item,dict):continue
  col=str(item.get('column') or '').strip()
  if not col or col in seen:continue
  seen.add(col)
  out.append({'column':col,
              'dir':'desc' if str(item.get('dir') or '').strip().lower()=='desc' else 'asc'})
 return out
LIST_VIEW_TABLE='一覧表示設定マスタ'
ROW_GAP_MIN=1
ROW_GAP_MAX=5
ROW_GAP_DEFAULT=3

def normalize_row_gap(value):
 """行間の段階へ丸める。数値でなければ既定。"""
 try:n=int(float(value))
 except (TypeError,ValueError):return ROW_GAP_DEFAULT
 return max(ROW_GAP_MIN,min(ROW_GAP_MAX,n))

def list_view_settings_for(c,target):
 if LIST_VIEW_TABLE not in tables(c):return {'rowGap':ROW_GAP_DEFAULT}
 target=str(target or '').strip()
 if not target:return {'rowGap':ROW_GAP_DEFAULT}
 cur=c.cursor()
 cur.execute('SELECT [行間] FROM [一覧表示設定マスタ] WHERE [対象]=?',[target])
 row=cur.fetchone()
 if not row or row[0] is None:return {'rowGap':ROW_GAP_DEFAULT}
 return {'rowGap':normalize_row_gap(row[0])}
DISPLAY_RULE_TABLE='表示ルールマスタ'
RULE_OPS=('eq','ne','contains','startsWith','endsWith','empty','notEmpty',
          'gt','ge','lt','le','between','regex','formula')
RULE_OPS_NO_RIGHT=('empty','notEmpty','formula')
RULE_SELF_MODES=('raw','shown')
RULE_COLORS=('','ok','ng','warn','muted')
RULE_EXPR_MAX=2000

def _normalize_operand(raw,allow_value=True):
 """条件の片側。self(この列) / column(他の列) / value(固定値) / calc(式・§9.464)。

 式の中身はここでは解かない——評価は画面の`WL.formula`の1箇所（二重に持たない）。
 読めない式は画面で「当たらない」に倒れる（固定値の正規表現と同じ扱い）。"""
 if not isinstance(raw,dict):return None
 kind=str(raw.get('kind') or '').strip()
 if kind=='self':return {'kind':'self'}
 if kind=='calc':
  expr=str(raw.get('expr') or '').strip()[:RULE_EXPR_MAX]
  return {'kind':'calc','expr':expr} if expr else None
 if kind=='column':
  col=str(raw.get('column') or '').strip()[:120]
  return {'kind':'column','column':col} if col else None
 if kind=='value' and allow_value:
  return {'kind':'value','value':str(raw.get('value') if raw.get('value') is not None else '')[:120]}
 return None
RULE_GROUP_DEPTH=2

def normalize_rule_conditions(raw,depth=0):
 """保存できる条件の配列へ整える。壊れた条件は落とす(全体は捨てない)。

 **落とすのは1件だけにする**——1つの入力ミスでルール全体が消えると、
 利用者からは「保存したのに戻っている」としか見えない。"""
 if not isinstance(raw,list):return []
 out=[]
 # 「または」（`join:'or'`＝そこから新しい群）。**落とした条件が群の頭だったら、次に残る条件が
 # 頭を継ぐ**——落としたせいで2つの群が「かつ」でつながると、当たる行が黙って変わる。
 or_next=False
 for item in raw:
  if not isinstance(item,dict):continue
  or_next=or_next or item.get('join')=='or'
  # かっこの組（利用者の指示「かっこも入れられるようにしたい」）。中も同じ決まりで整え、空の組は落とす。
  if item.get('kind')=='group':
   inner=normalize_rule_conditions(item.get('conditions'),depth+1)
   if not inner:continue
   if depth>=RULE_GROUP_DEPTH:
    # 深すぎる組は平らに並べる。組の頭の「または」は中の1つ目が継ぐ。
    if or_next and out:inner[0]=dict(inner[0],join='or')
    elif 'join' in inner[0]:inner[0]={k:v for k,v in inner[0].items() if k!='join'}
    out.extend(inner);or_next=False;continue
   grp={'kind':'group','conditions':inner}
   if or_next and out:grp['join']='or'
   or_next=False
   out.append(grp);continue
  op=str(item.get('op') or '').strip()
  if op not in RULE_OPS:continue
  left=_normalize_operand(item.get('left'))
  if not left:continue
  # 「式が真なら」は左辺が式のときだけ意味を持つ（他の片側では真偽を作れない）。
  if op=='formula' and left.get('kind')!='calc':continue
  cond={'left':left,'op':op}
  if op not in RULE_OPS_NO_RIGHT:
   right=_normalize_operand(item.get('right'))
   if not right:continue
   cond['right']=right
   if op=='between':
    right2=_normalize_operand(item.get('right2'))
    if not right2:continue
    cond['right2']=right2
  # 先頭の条件は群を始めるまでもない（「もし」）ので印を持たない。
  if or_next and out:cond['join']='or'
  or_next=False
  out.append(cond)
 return out

def rule_self_mode(v):
 """条件が見る列の値（§9.474）を 'raw'／'shown' へ。読めなければ 'raw'（今までの動き）。"""
 t=str(v or '').strip()
 return t if t in RULE_SELF_MODES else 'raw'

def display_rule_options(c):
 """{ルール名: {'self': 'raw'|'shown'}}。列がまだ無い古い表では空（全部 raw）。"""
 if DISPLAY_RULE_TABLE not in tables(c):return {}
 have={r[1] for r in c.cursor().execute(f'PRAGMA table_info([{DISPLAY_RULE_TABLE}])')}
 if '列の値' not in have:return {}
 out={}
 for name,mode in c.cursor().execute('SELECT [ルール名],[列の値] FROM [表示ルールマスタ] ORDER BY [ルール名],[表示順],[ID]'):
  name=str(name or '').strip()
  if name and name not in out:out[name]={'self':rule_self_mode(mode)}
 return out

def display_rules(c):
 """{ルール名: [{'conditions':[...], 'text':..., 'color':...}, ...]}。

 壊れたJSONの行は**その行だけ**落とす(ルールごと消さない)。"""
 if DISPLAY_RULE_TABLE not in tables(c):return {}
 cur=c.cursor()
 cur.execute('SELECT [ルール名],[表示順],[条件JSON],[表示値],[色] FROM [表示ルールマスタ] '
             'ORDER BY [ルール名],[表示順],[ID]')
 out={}
 for name,_seq,cond,text,color in cur.fetchall():
  name=str(name or '').strip()
  if not name:continue
  try:parsed=json.loads(cond) if cond else []
  except Exception as _e:quiet('保存された値を読めない（既定で続ける）',_e);continue
  out.setdefault(name,[]).append({
   'conditions':normalize_rule_conditions(parsed),
   'text':str(text or ''),
   'color':str(color or '').strip() if str(color or '').strip() in RULE_COLORS else '',
  })
 return out

def display_rule_usage_all(c):
 """ルール名 → 参照している列の一覧。**編集画面で「どこで使っているか」を
 出すため**に使う。列側の参照はルールに書かれていないので、ここで引かないと
 「他の列にも効くと知らずに直す」ことになる(読み替えは複数の列で使い回す
 前提で作ってあるので、これは実際に起こる)。1回のクエリでまとめて返す
 ——ルールごとに引くと、ルールの数だけ問い合わせが増える。"""
 if COLUMN_LAYOUT_TABLE not in tables(c):return {}
 have={r[1] for r in c.cursor().execute(f'PRAGMA table_info([{COLUMN_LAYOUT_TABLE}])')}
 if '読み替えルール' not in have:return {}
 cur=c.cursor()
 cur.execute('SELECT [読み替えルール],[対象],[列名] FROM [列レイアウトマスタ] '
             "WHERE [読み替えルール] IS NOT NULL AND [読み替えルール]<>'' "
             'ORDER BY [対象],[表示順]')
 out={}
 for rule,target,col in cur.fetchall():
  out.setdefault(str(rule or ''),[]).append({'target':str(target or ''),'column':str(col or '')})
 return out
