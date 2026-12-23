# -*- coding: utf-8 -*-
"""設備停止・行表示・勤務体系の**読む側の凍結した Python 版**（消す前の`schedule_repo.py`・§9.781）。

製品では Rust の`stop_read.rs`が答える。ここは書き手の試験・約束の試験が「正」として使う写しで、直さない（P7 で一緒に消す）。
"""
from backend.db_access import tables
from backend.quiet import quiet
from backend.repositories.master_repo import normalize_equipment_name

STOP_REASON_TABLE='設備停止マスタ'
STOP_EQUIPMENT_ALL='*'
STOP_SUB_TABLE='設備停止サブカテゴリマスタ'
STOP_SUB_ROOT=0   # 親なしは 0（NULL にすると UNIQUE が1件も止めない）
_STOP_SUB_COLS=('[サブカテゴリID],[停止理由ID],[名称],[標準所要分],[表示順],[有効],'
                '[更新日時],[更新者ID],[親サブカテゴリID],[既定]')

def stop_equipment_list(stored):
 """保存文字列を設備名のリストへ。'*'は ['*'] を返す。"""
 s=str(stored or '').strip()
 if not s:return []
 if s==STOP_EQUIPMENT_ALL:return [STOP_EQUIPMENT_ALL]
 return [p.strip() for p in s.replace('、',',').split(',') if p.strip()]

def stop_equipment_matches(stored,equipment):
 """この対象設備に、指定の設備が含まれるか。"""
 items=stop_equipment_list(stored)
 if not items:return False
 if items[0]==STOP_EQUIPMENT_ALL:return True
 target=normalize_equipment_name(equipment)
 if not target:return False
 return any(normalize_equipment_name(x)==target for x in items)

def stop_sub_row(c_master,sub_id):
 """1件。**無効化済みも返す**(消えた内訳を参照している予定の名前を出すため)。"""
 if STOP_SUB_TABLE not in tables(c_master):return None
 cur=c_master.cursor()
 cur.execute(f'SELECT {_STOP_SUB_COLS} FROM [設備停止サブカテゴリマスタ] WHERE [サブカテゴリID]=?',[sub_id])
 return cur.fetchone()

STOP_CATEGORY_TABLE='設備停止分類マスタ'

STOP_CATEGORY_SEEDS=('保全','段取り','待ち','突発')

def stop_category_rows(c_master):
 # 表を作る（既定の分類と使用中の分類を入れる）のは Rust（`stop_master.rs`・§9.750）。
 # まだ無いあいだは**既定の分類を読み取り専用で返す**（ID は無い・最初の書込で本物になる）。
 if STOP_CATEGORY_TABLE not in tables(c_master):
  return [(None,n,'',(i+1)*10,-1,None,'') for i,n in enumerate(STOP_CATEGORY_SEEDS)]
 cur=c_master.cursor()
 cur.execute('SELECT [分類ID],[名称],[色キー],[表示順],[有効],[更新日時],[更新者ID] FROM [設備停止分類マスタ] ORDER BY [表示順],[名称]')
 return [r for r in cur.fetchall() if (True if r[4] is None else bool(r[4]))]

def stop_category_names(c_master):
 return [str(r[1] or '').strip() for r in stop_category_rows(c_master) if str(r[1] or '').strip()]

ROW_STYLE_TABLE='行表示マスタ'

ROW_TITLE_LOOK_COLUMN='題名の見せ方'

ROW_TITLE_PLACE_COLUMN='題名の位置'

ROW_TITLE_ALIGN_COLUMN='題名の揃え'

ROW_TITLE_LOOKS=(
 ('',      '文字だけ','いまの見え方。色は行の地に出ます（既定）'),
 ('バッジ','バッジ',  '名前を札にして、色を札に乗せます。行の地は塗りません'),
 ('帯',    '帯',      '束ねたマスぜんぶを色の面にします。いちばん目立ちます'),
)

ROW_TITLE_PLACES=(
 ('',    '内容の列','日付・時刻・区分はそのまま残ります（既定）'),
 ('全幅','行いっぱい','操作の列を除いて、行の左端から端まで使います'),
)

ROW_TITLE_ALIGNS=(
 ('',    '左',  '既定'),
 ('中央','中央','紙で目立たせたいとき'),
 ('右',  '右',  ''),
)

ROW_TITLE_TIME_COLUMN='題名に時間'

ROW_TITLE_TIMES=(
 ('',    '出す',  '所要時間を（ ）で名前の横に添えます（既定）'),
 ('なし','出さない','名前だけにします'),
)

def normalize_row_title_time(v):return _norm_choice(v,ROW_TITLE_TIMES)

def _norm_choice(value,table):
 v=str(value or '').strip()
 return v if any(v==k for k,_l,_n in table) else ''

def normalize_row_title_look(v):return _norm_choice(v,ROW_TITLE_LOOKS)

def normalize_row_title_place(v):return _norm_choice(v,ROW_TITLE_PLACES)

def normalize_row_title_align(v):return _norm_choice(v,ROW_TITLE_ALIGNS)

def row_style_rows(c_master):
 # 表を作るのは Rust の書き手（`desktop/core/src/row_style.rs`・§9.748）。無ければ空として読む。
 if ROW_STYLE_TABLE not in tables(c_master):return []
 cur=c_master.cursor()
 cur.execute('SELECT [行表示ID],[区分キー],[色キー],[アイコン],[アイコン表示],[有効],[更新日時],[更新者ID],'
             '[題名の見せ方],[題名の位置],[題名の揃え],[題名に時間] FROM [行表示マスタ] ORDER BY [区分キー]')
 return [r for r in cur.fetchall() if (True if r[5] is None else bool(r[5]))]

def stop_equipment_label(stored):
 """人が読む形("すべての設備" / "設備A / 設備B")。エラー文言と画面で共用。"""
 items=stop_equipment_list(stored)
 if not items:return '(未設定)'
 if items[0]==STOP_EQUIPMENT_ALL:return 'すべての設備'
 return ' / '.join(items)

STOP_LINK_NONE=''

STOP_LINK_BLADESET='bladeset'

STOP_LINK_FEATURES=(
 {'key':STOP_LINK_NONE,'label':'なし',
  'note':'行き先を持たない、ふつうの設備停止です。'},
 # 札の一言は**短く**（長いと札の中で見切れる）。詳しい説明は欄の下の
 # 注意書き（`master-defs.js`の`hint`）が持つ。
 {'key':STOP_LINK_BLADESET,'label':'刃組ガイダンス',
  'note':'予定の行から刃組ガイダンスを開きます'},
)

def stop_link_key(value):
 """保存する連携機能の鍵。**知らない鍵は空(なし)へ倒す**——綴りの間違いが
    「押しても何も起きないボタン」として残るより、なしのほうが読める。"""
 v=str(value or '').strip()
 return v if any(f['key']==v for f in STOP_LINK_FEATURES) else STOP_LINK_NONE

def stop_link_label(value):
 """人が読む形。エラー文言と画面で共用する。"""
 v=stop_link_key(value)
 return next((f['label'] for f in STOP_LINK_FEATURES if f['key']==v),'なし')

def stop_sub_rows(c_master,stop_reason_id=None):
 """有効なサブカテゴリ。
    r: サブカテゴリID,停止理由ID,名称,標準所要分,表示順,有効,更新日時,更新者ID,親サブカテゴリID,既定
    **並びは「親 → その子」**（`[親サブカテゴリID]`が0の行が先）。"""
 if STOP_SUB_TABLE not in tables(c_master):return []
 cur=c_master.cursor()
 cur.execute(f'SELECT {_STOP_SUB_COLS} FROM [設備停止サブカテゴリマスタ] ORDER BY [停止理由ID],[表示順],[名称]')
 rows=[]
 target=None if stop_reason_id in (None,'') else int(stop_reason_id)
 for r in cur.fetchall():
  if not (True if r[5] is None else bool(r[5])):continue
  if target is not None and int(r[1] or 0)!=target:continue
  rows.append(r)
 # 親を先に、その直後へ子を並べる（画面が木を組み直さずに描ける）。
 top=[r for r in rows if not int(r[8] or 0)]
 kids={}
 for r in rows:
  p=int(r[8] or 0)
  if p:kids.setdefault(p,[]).append(r)
 out=[]
 for r in top:
  out.append(r)
  out.extend(kids.pop(int(r[0]),[]))
 # 親を失った子（親だけ消された）も落とさない——見えないと消せない。
 for rest in kids.values():out.extend(rest)
 return out

def stop_default_sub(c_master,stop_reason_id,parent_sub_id=STOP_SUB_ROOT):
 """最初から選ばれている内訳のID（§9.397、利用者の指示）。

 「内訳は1つしかない場合はそれを既定に。2つ以上あっても既定のものを
   設定して登録できるようにしてください」

    順は **①候補が1つならそれ ②`[既定]`の印がある行 ③無し（未選択）**。
    ①を①に置くのは利用者の言葉どおりで、**印を付け忘れていても迷わせない**
    ため——選択肢が1つしかない場面で「選んでください」と出すのは、
    できないことを聞いているのと同じ（§CLAUDE 2）。

    **答えるのはここ1箇所**（§9.163）。予定の登録画面とマスタ管理の両方が
    この答えを読む——2つの画面が別々に数えると、「既定」と出ている内訳と
    実際に選ばれる内訳が食い違う。"""
 pid=int(stop_reason_id or 0);parent=int(parent_sub_id or 0)
 kids=[r for r in stop_sub_rows(c_master,pid) if int(r[8] or 0)==parent]
 if not kids:return None
 if len(kids)==1:return kids[0][0]
 hit=next((r for r in kids if (r[9] if len(r)>9 else 0)),None)
 return hit[0] if hit else None

def stop_default_sub_map(c_master):
 """{'停止理由ID:親サブカテゴリID': サブカテゴリID}。画面が段ごとに
    聞き直さずに済むよう、1度の問い合わせで全部答える。"""
 groups={}
 for r in stop_sub_rows(c_master):
  groups.setdefault((int(r[1] or 0),int(r[8] or 0)),[]).append(r)
 out={}
 for (pid,parent),kids in groups.items():
  if len(kids)==1:pick=kids[0][0]
  else:
   hit=next((r for r in kids if (r[9] if len(r)>9 else 0)),None)
   pick=hit[0] if hit else None
  if pick is not None:out['%d:%d'%(pid,parent)]=pick
 return out

def stop_sub_counts(c_master):
 """{停止理由ID: 1段目の件数}。一覧が「内訳を持つ停止内容」を1度の
    問い合わせで見分けられるようにする(行ごとに聞き直すと設備停止の数だけ
    往復する)。**数えるのは1段目だけ**——2段目まで足すと、同じ「3件」が
    「3つに分かれる」なのか「3つの内訳の合計」なのか読めない。"""
 out={}
 for r in stop_sub_rows(c_master):
  if int(r[8] or 0):continue
  pid=int(r[1] or 0)
  out[pid]=out.get(pid,0)+1
 return out

STOP_MINUTES_TABLE='設備停止時間マスタ'

STOP_MINUTES_SEEDS=(10,15,20,30,45,60,90,120,180,240)

STOP_MINUTES_STEP=5

def stop_minutes_rows(c_master):
 """r: 時間ID,分,表示順,有効,更新日時,更新者ID。**分の小さい順**に返す
    ——数の並びは1通りしかないので、[表示順]で並べ替えさせない
    (並べ替えられる形にすると「120の次が45」の一覧を作れてしまう)。"""
 # 表を作る（種を入れる）のは Rust の書き手（`desktop/core/src/stop_minutes.rs`・§9.749）。
 # まだ作られていないあいだは**種の値を読み取り専用で返す**（ID は無い・最初の書込で本物になる）。
 if STOP_MINUTES_TABLE not in tables(c_master):
  return [(None,float(m),(i+1)*10,-1,None,'') for i,m in enumerate(STOP_MINUTES_SEEDS)]
 cur=c_master.cursor()
 cur.execute('SELECT [時間ID],[分],[表示順],[有効],[更新日時],[更新者ID] FROM [設備停止時間マスタ]')
 rows=[r for r in cur.fetchall() if (True if r[3] is None else bool(r[3]))]
 return sorted(rows,key=lambda r:float(r[1] or 0))

def stop_minutes_values(c_master):
 return [float(r[1] or 0) for r in stop_minutes_rows(c_master)]

def stop_minutes_slider(c_master):
 """スライダーの範囲。**選択肢そのものから作る**(§9.163)——別の設定値に
    すると「選択肢には240分があるのにスライダーは120分で止まる」が起きる。
    選択肢が1件以下なら`None`。画面はそのときスライダーを出さない
    (動かせない目盛りを置かない・§CLAUDE 4)。"""
 vals=stop_minutes_values(c_master)
 if len(vals)<2:return None
 lo,hi=min(vals),max(vals)
 if hi<=lo:return None
 return {'min':lo,'max':hi,'step':float(STOP_MINUTES_STEP)}

def stop_default_minutes(c_master,stop_reason_id,sub_id=None):
 """登録の画面を開いたときに**最初から選ばれている分**。
    効く順は「サブカテゴリの標準所要分 → 設備停止の標準所要分 → 無し」。
    **答えるのはここ1箇所**(§9.163)——画面とサーバーで順番がずれると、
    出ている数字と実際に入る数字が食い違う。"""
 # **内訳が2段になった**（§9.390）ので、下から順に見る
 # （内訳の内訳 → 内訳 → 停止内容 → 無し）。
 sid=None if sub_id in (None,'') else int(sub_id)
 while sid:
  sub=stop_sub_row(c_master,sid)
  if not sub:break
  if sub[3] is not None and str(sub[3]).strip()!='':
   try:return float(sub[3])
   except (TypeError,ValueError):quiet('サブカテゴリの標準所要分を読めない（親の値へ倒す）',None)
  sid=int(sub[8] or 0)
 if STOP_REASON_TABLE not in tables(c_master):return None
 cur=c_master.cursor()
 cur.execute('SELECT [標準所要分] FROM [設備停止マスタ] WHERE [停止理由ID]=?',[stop_reason_id])
 row=cur.fetchone()
 if row and row[0] is not None and str(row[0]).strip()!='':
  try:return float(row[0])
  except (TypeError,ValueError):quiet('設備停止の標準所要分を読めない（既定なしで続ける）',None)
 return None

def pad_hm(v):
 """'8:15' -> '08:15'。**HH:MMへそろえて保存する**——HTMLの
 `input[type=time]`は2桁の時しか読まないので、1桁で保存された区分は
 編集画面で**空欄になり、そのまま保存すると400で断られる**（旧フラット
 マスタからの移行分が実際にそうなっていた）。"""
 t=str(v or '').strip().split(':')
 try:return '%02d:%02d'%(int(t[0]),int(t[1]))
 except Exception:return str(v or '').strip()
