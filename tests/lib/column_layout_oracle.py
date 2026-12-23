"""column_layout_oracle.py: 列レイアウトマスタ・個人設定マスタの書き手の**Python 版の写し**（§9.770・凍結）。

書き手は Rust の`desktop/core/src/column_layout.rs`の1か所へ移した（本番の Python からは消してある）。この写しは
**Python 版が何と答えていたか**を残し、`test_columnlayout.py`（Rust の書き手との突き合わせ）と、書き手を道具に使う
`test_colscope.py`・`test_displayrule.py`が使う。読む側（`column_layout_for`・`column_layout_owner`）も写し（`list_read_oracle.py`・§9.780）。Python 側を消す段（P7）で、この写しだけが残る。
"""
import json

from oracle_who import request_user_id
from backend.db_access import add_missing_columns, ensure_audit_columns, tables
from backend.routes.body import Body, any_
from list_read_oracle import (
    COLUMN_LAYOUT_SCOPE_TABLE, COLUMN_LAYOUT_TABLE, column_layout_for, column_layout_owner, normalize_align, normalize_column_width,
    normalize_format, normalize_place, spec_json,
)

# 表示列の編集の段（§9.512。いまの答えは Rust の`edit_levels.rs`・ここは写し）
COLUMN_EDIT_NONE='変更不可'
COLUMN_EDIT_SELF='自分の分だけ'
COLUMN_EDIT_FULL='編集可'
COLUMN_EDIT_LEVELS=(COLUMN_EDIT_NONE,COLUMN_EDIT_SELF,COLUMN_EDIT_FULL)
COLUMN_EDIT_DEFAULT=COLUMN_EDIT_FULL

def normalize_column_edit(value):
 """保存値 -> 3段のどれか。知らない綴り・空欄は既定（編集可）。"""
 v=str(value or '').strip()
 return v if v in COLUMN_EDIT_LEVELS else COLUMN_EDIT_DEFAULT

def column_edit_can(level,action):
 """この段で何ができるか。**ここ1箇所が答える**（§9.163）。

   'own'    … 自分だけの見せ方を保存する・みんなと同じ⇄自分だけを切り替える
   'common' … みんなと同じの見せ方を保存する
 """
 lv=normalize_column_edit(level)
 if action=='own':return lv in (COLUMN_EDIT_SELF,COLUMN_EDIT_FULL)
 if action=='common':return lv==COLUMN_EDIT_FULL
 return False

def column_edit_capabilities(level):
 """画面へ渡す「できること」。判定を画面へ書き写さないための窓口。"""
 lv=normalize_column_edit(level)
 return {'columnEdit':lv,
         'canEditOwnColumns':column_edit_can(lv,'own'),
         'canEditCommonColumns':column_edit_can(lv,'common')}

# 段が掛からない対象。`report:<設備>`は**帳票の紙の配置**（§9.174）で、同じ
# 列レイアウトマスタに住んでいるが「表示列」ではない（帳票ブロック・帳票
# レイアウトマスタと組で決めるもの）。住まいが同じだけで絞ると、帳票を
# 直す人が表示列の段で止まる。
COLUMN_EDIT_EXEMPT_PREFIXES=('report:',)

def column_edit_applies(target):
 """その対象に「表示列の編集」の段が掛かるか。"""
 return not str(target or '').startswith(COLUMN_EDIT_EXEMPT_PREFIXES)

def column_edit_for_target(level,target):
 """その対象で何ができるか（画面の列の設定パネルが読む）。"""
 if not column_edit_applies(target):
  return {'columnEdit':COLUMN_EDIT_FULL,'canEditOwnColumns':True,'canEditCommonColumns':True}
 return column_edit_capabilities(level)

def column_edit_check(level,owner,target=''):
 """列の見せ方を保存してよいか。`owner`は保存先（''＝みんなと同じ）。
    `(ok, reason)`を返す。理由は**次にすること**まで言う。"""
 if target and not column_edit_applies(target):return True,''
 lv=normalize_column_edit(level)
 if not column_edit_can(lv,'own'):
  return False,('この端末の「表示列の編集」は「変更不可」です。列の並び・幅・表示は保存されません。'
                '変更が要る場合は、アクセス権限マスタで「表示列の編集」を上げてもらってください。')
 if not owner and not column_edit_can(lv,'common'):
  return False,('この端末の「表示列の編集」は「自分の分だけ」です。みんなと同じ表示列は変えられません。'
                '列の設定で「自分だけ」に切り替えてから変えてください。')
 return True,''

def ensure_column_layout_table(c):
 names=tables(c);created=False
 if COLUMN_LAYOUT_TABLE not in names:
  cur=c.cursor()
  cur.execute('CREATE TABLE [列レイアウトマスタ] ([ID] INTEGER PRIMARY KEY AUTOINCREMENT, '
              '[対象] TEXT, [列名] TEXT, [表示名] TEXT, [表示順] INTEGER, [幅] INTEGER, [表示] INTEGER, '
              '[書式種別] TEXT, [書式パターン] TEXT, [小数桁] INTEGER, [桁区切り] INTEGER, '
              '[単位前] TEXT, [単位後] TEXT, [読み替えルール] TEXT, '
              '[登録者ID] TEXT, [更新者ID] TEXT, [登録日時] DATETIME, [更新日時] DATETIME)')
  cur.execute('CREATE UNIQUE INDEX [UX_列レイアウトマスタ] ON [列レイアウトマスタ] ([対象],[列名])')
  c.commit();created=True
 ensure_audit_columns(c,COLUMN_LAYOUT_TABLE)
 # 既存DBへの追加(他マスタと同じ「無ければ足す」方式)。
 # 計算式(§9.111 ⑦): データ側に無い列を、既にある列から作る。**列の1行**
 # として持つので、並び・幅・書式・読み替えはそのまま効く。
 # 幅固定(§9.119): 幅を「自動(内容に合わせる)/手で決めた幅/固定」の3つで持つ。
 # 自動と手動は[幅]の有無で分かるが、**固定はもう1つの状態**なので列を足す
 # (幅を持ったまま「もう動かさない」と言えるようにするため)。
 # 並べ替え(§9.187): 種類が混ざったときの塊の順・数字混じりの読み順・
 # 生の値/変換後のどちらで並べるか。**1列ぶんをJSONで持つ**——中身は
 # 3つで、増えるたびに列を足すと移行が要る（表示だけの設定なので、
 # SQLで絞り込む相手にはならない）。
 add_missing_columns(c,COLUMN_LAYOUT_TABLE,
                    (('表示','INTEGER'),('表示名','TEXT'),
                     ('書式種別','TEXT'),('書式パターン','TEXT'),('小数桁','INTEGER'),
                     ('桁区切り','INTEGER'),('単位前','TEXT'),('単位後','TEXT'),
                     ('読み替えルール','TEXT'),('計算式','TEXT'),('幅固定','INTEGER'),
                     ('並べ替え','TEXT'),
                   # 揃え(§9.239 ④)。**2列に分ける**——値と見出しは別の設定で、
                   # 「見出しだけ中央」「見出しは値に追従」を1つの値では書けない。
                     ('値揃え','TEXT'),('見出し揃え','TEXT'),
                     # 段組の配置(§9.553)。**1列ぶんをJSONで持つ**（段・何マス目から・何マスぶん）。
                     ('配置','TEXT'),
                     # 所有者(§9.259): **空欄＝みんなのもの**。既存の行はそのまま
                   # 共通の設定として効き続ける（フィルタの[所有者ID]・§9.172と
                   # 同じ約束）。**NULLにしないこと**——SQLiteの一意索引は
                   # NULL同士を「違う」と見るので、同じ列の行を何本でも作れて
                   # しまう。NOT NULL DEFAULT '' で必ず値を持たせる。
                     ('所有者ID',"TEXT NOT NULL DEFAULT ''")))
 # 鍵は(対象,列名)から(対象,列名,所有者ID)へ張り直す。所有者を足した以上、
 # 古い鍵のままでは**同じ列の個人設定を1つも作れない**。
 cur=c.cursor()
 idx={r[1] for r in cur.execute(f'PRAGMA index_list([{COLUMN_LAYOUT_TABLE}])')}
 if 'UX_列レイアウトマスタ_所有者' not in idx:
  cur.execute(f"UPDATE [{COLUMN_LAYOUT_TABLE}] SET [所有者ID]='' WHERE [所有者ID] IS NULL")
  if 'UX_列レイアウトマスタ' in idx:cur.execute('DROP INDEX [UX_列レイアウトマスタ]')
  cur.execute('CREATE UNIQUE INDEX [UX_列レイアウトマスタ_所有者] ON '
              '[列レイアウトマスタ] ([対象],[列名],[所有者ID])')
  c.commit()
 return created

def ensure_column_layout_scope_table(c):
 names=tables(c);created=False
 if COLUMN_LAYOUT_SCOPE_TABLE not in names:
  cur=c.cursor()
  cur.execute('CREATE TABLE [列レイアウト個人設定マスタ] ([設定ID] INTEGER PRIMARY KEY AUTOINCREMENT, '
              '[利用者ID] TEXT, [対象] TEXT, [有効] INTEGER, '
              '[登録者ID] TEXT, [更新者ID] TEXT, [登録日時] DATETIME, [更新日時] DATETIME)')
  cur.execute('CREATE UNIQUE INDEX [UX_列レイアウト個人設定マスタ] ON '
              '[列レイアウト個人設定マスタ] ([利用者ID],[対象])')
  c.commit();created=True
 ensure_audit_columns(c,COLUMN_LAYOUT_SCOPE_TABLE)
 return created

def column_layout_scope_set(c,target,user_id,personal,updated_by=''):
 """共通⇄個人を切り替える。戻り値は切り替えた後が個人かどうか。

 **個人にするときは、いま見えている共通の設定を写してから切り替える**
 ——白紙から始めると、こだわって作った並びが押した瞬間に消えたように見える。
 **共通へ戻すときは個人の行を消さない**（また個人へ戻せば続きから使える）。
 消したいときは列の設定パネルの「まっさらに戻す」を使う。"""
 uid=str(user_id or '').strip();target=str(target or '').strip()
 if not uid or not target:return False
 ensure_column_layout_scope_table(c)
 cur=c.cursor()
 if personal:
  # 個人の行がまだ1つも無ければ、共通をそのまま写す。
  ensure_column_layout_table(c)
  cur.execute('SELECT COUNT(*) FROM [列レイアウトマスタ] WHERE [対象]=? AND [所有者ID]=?',[target,uid])
  if not int((cur.fetchone() or [0])[0] or 0):
   have=[r[1] for r in cur.execute(f'PRAGMA table_info([{COLUMN_LAYOUT_TABLE}])')]
   copy=[n for n in have if n not in ('ID','所有者ID','登録者ID','更新者ID','登録日時','更新日時')]
   if copy:
    cols=','.join('['+n+']' for n in copy)
    cur.execute(f'INSERT INTO [列レイアウトマスタ] ({cols},[所有者ID],[登録者ID],[更新者ID],[登録日時],[更新日時]) '
                f'SELECT {cols},?,?,?,Now(),Now() FROM [列レイアウトマスタ] '
                'WHERE [対象]=? AND [所有者ID]=?',
                [uid,str(updated_by or uid)[:50],str(updated_by or uid)[:50],target,''])
 cur.execute('SELECT [設定ID] FROM [列レイアウト個人設定マスタ] WHERE [利用者ID]=? AND [対象]=?',[uid,target])
 row=cur.fetchone()
 if row:
  cur.execute('UPDATE [列レイアウト個人設定マスタ] SET [有効]=?,[更新者ID]=?,[更新日時]=Now() WHERE [設定ID]=?',
              [-1 if personal else 0,str(updated_by or uid)[:50],row[0]])
 else:
  cur.execute('INSERT INTO [列レイアウト個人設定マスタ] ([利用者ID],[対象],[有効],[登録者ID],[更新者ID],[登録日時],[更新日時]) '
              'VALUES (?,?,?,?,?,Now(),Now())',
              [uid,target,-1 if personal else 0,str(updated_by or uid)[:50],str(updated_by or uid)[:50]])
 c.commit()
 return bool(personal)

def _layout_column_maps(sorts,aligns,places):
 """列ごとの並べ替え・揃え・配置を、書く形へ整える（`set_column_layout()`の下ごしらえ）。
 **どれも既定の行は持たない**（`extra`で「設定がある列」を数えるので、空の指定を残すと
 並びに載っていない列が理由なく生き残る）。"""
 sortspec={}
 for k,v in (sorts if isinstance(sorts,dict) else {}).items():
  txt=spec_json(v)
  if txt:sortspec[str(k or '').strip()]=txt
 # 揃え(§9.239 ④)。
 align={}
 for k,v in (aligns if isinstance(aligns,dict) else {}).items():
  if not isinstance(v,dict):continue
  va=normalize_align(v.get('data'));ha=normalize_align(v.get('head'),True)
  if va or ha:align[str(k or '').strip()]={'data':va,'head':ha}
 # 段組の配置(§9.553)。読めない・盤からはみ出す値は持たない（自動で置く）。
 place={}
 for k,v in (places if isinstance(places,dict) else {}).items():
  pl=normalize_place(v)
  if pl and str(k or '').strip():place[str(k).strip()]=pl
 return sortspec,align,place

def set_column_layout(c,target,order,widths,uid,hidden=None,names=None,formats=None,rules=None,
                      formulas=None,locks=None,sorts=None,aligns=None,fields=None,owner='',places=None):
 """対象(target)の行をまとめて書き直す。渡された順序がそのまま表示順になる。

 **並び(order)は必ず全体を送ること。** 部分的な並べ替えは「どちらが正か」が
 決まらない(A→Bの移動とC→Dの移動が別々に走ると結果が定まらない)。

 **それ以外は「送った項目だけ書く」**(§9.212 ②、利用者の指示
 「修正した内容が戻されたりしないために」)。`fields`に名前が入っている
 項目だけを引数の値で置き換え、**入っていない項目は今の値をそのまま残す**。
 `fields=None`のときは今までどおり全部を引数の値にする(＝全置換)。

 以前は常に全置換で、**渡し忘れた設定が黙って消えていた**——実際に
 計算式で作った列が全部消える(§9.113)・列ごとの並べ替えが消える(§9.211 ①)・
 幅固定が解ける(§9.119)の3回起きている。呼ぶ側が十数箇所に散っている以上、
 「全部渡す」を各所で守らせるのは無理筋なので、**入口で安全側に倒す**。
 パス設定マスタが§9.192で同じ理由で同じ形にしてある。"""
 ensure_column_layout_table(c)
 target=str(target or '').strip()
 if not target:raise ValueError('対象を指定してください。')
 if fields is not None:
  # **残す値は同じ所有者の行から取る**——共通から取ると、個人設定を
  # 1項目だけ触った瞬間に残りが共通の値で塗り替わる。
  keep=column_layout_for(c,target,str(owner or ''))
  own=set(fields)
  if 'order'    not in own:order=keep['order']
  if 'widths'   not in own:widths=keep['widths']
  if 'hidden'   not in own:hidden=keep['hidden']
  if 'names'    not in own:names=keep['names']
  if 'formats'  not in own:formats=keep['formats']
  if 'rules'    not in own:rules=keep['rules']
  if 'formulas' not in own:formulas=keep['formulas']
  if 'locks'    not in own:locks=keep['locks']
  if 'sorts'    not in own:sorts=keep['sorts']
  if 'aligns'   not in own:aligns=keep['aligns']
  if 'places'   not in own:places=keep['places']
 widths=widths if isinstance(widths,dict) else {}
 hide={str(x or '').strip() for x in (hidden or []) if str(x or '').strip()}
 label=names if isinstance(names,dict) else {}
 fmt=formats if isinstance(formats,dict) else {}
 rule=rules if isinstance(rules,dict) else {}
 formula=formulas if isinstance(formulas,dict) else {}
 lock={str(x or '').strip() for x in (locks or []) if str(x or '').strip()}
 sortspec,align,place=_layout_column_maps(sorts,aligns,places)
 cur=c.cursor()
 # 所有者の行だけを書き直す(§9.259)。**所有者を絞り忘れると、個人の設定を
 # 保存した瞬間に共通の設定が消える**（あるいはその逆）。
 owner=str(owner or '')
 cur.execute('DELETE FROM [列レイアウトマスタ] WHERE [対象]=? AND [所有者ID]=?',[target,owner])

 def write(name,seq):
  f=normalize_format(fmt.get(name)) or {}
  a=align.get(name) or {}
  cur.execute('INSERT INTO [列レイアウトマスタ] ([対象],[列名],[表示名],[表示順],[幅],[表示],'
              '[書式種別],[書式パターン],[小数桁],[桁区切り],[単位前],[単位後],'
              '[読み替えルール],[計算式],[幅固定],[並べ替え],[値揃え],[見出し揃え],[配置],'
              '[所有者ID],[登録者ID],[更新者ID],[登録日時],[更新日時]) '
              'VALUES (?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,Now(),Now())',
              [target,name,str(label.get(name) or '').strip() or None,seq,
               normalize_column_width(widths.get(name)),
               0 if name in hide else -1,
               f.get('kind') or None,f.get('pattern') or None,
               f.get('decimals'),(-1 if f.get('thousands') else 0) if f else None,
               f.get('prefix') or None,f.get('suffix') or None,
               str(rule.get(name) or '').strip() or None,
               # 空文字はそのまま空文字で書く（NULLにすると計算列でなくなる）。
               (str(formula.get(name) or '').strip() if name in formula else None),
               -1 if name in lock else 0,
               sortspec.get(name) or None,
               a.get('data') or None,a.get('head') or None,
               json.dumps(place[name],ensure_ascii=False) if name in place else None,owner,uid,uid])

 seq=0;seen=set()
 for name in (order or []):
  name=str(name or '').strip()
  if not name or name in seen:continue
  seq+=1;seen.add(name)
  write(name,seq)
 # 並びに載っていない列でも、幅・表示名・書式・非表示のどれかが指定されて
 # いれば残す(列が増減しても記憶が消えないように。表示順は末尾扱いの0)。
 # **どれか1つでも拾い漏らすと、その設定だけが黙って消える**——並びを
 # 送らずに書式だけ保存した場合に実際に起きた。
 extra=[n for n in (list(widths)+list(label)+list(fmt)+list(rule)+list(formula)
                    +list(sortspec)+list(align)+list(place)+sorted(hide)+sorted(lock))
        if str(n or '').strip() and str(n).strip() not in seen]
 for name in extra:
  name=str(name).strip()
  if name in seen:continue
  seen.add(name)
  write(name,0)
 c.commit()
 return seq


def column_layout_personal_targets(c,user_id):
 """その人が個人の設定を使っている一覧の一覧。画面が「いくつ持っているか」を
 文字で出すために使う（黙って個人設定にしない・§3）。"""
 uid=str(user_id or '').strip()
 if not uid or COLUMN_LAYOUT_SCOPE_TABLE not in tables(c):return []
 cur=c.cursor()
 cur.execute('SELECT [対象] FROM [列レイアウト個人設定マスタ] WHERE [利用者ID]=? AND [有効]<>0 ORDER BY [対象]',[uid])
 return [str(r[0] or '').strip() for r in cur.fetchall() if str(r[0] or '').strip()]

# 幅の下限・上限。狭すぎると掴めなくなり、広すぎると他の列が押し出される。


_SPEC = {k: any_ for k in ('aligns','clear','formats','formulas','hidden','locks','names','order','places','rules','sorts','target','widths','scope')}


def save(c,x,level=''):
 """`POST /api/column-layout-master`の本体（状態コード, 本文）。`level`＝端末の「表示列の編集」。"""
 x=Body(_SPEC,dict(x));uid=request_user_id(x)
 target=x.text('target')
 if not target:return 400,{'error':'対象(target)を指定してください。'}
 order=x.get('order');widths=x.get('widths');hidden=x.get('hidden');names=x.get('names')
 formats=x.get('formats');rules=x.get('rules');formulas=x.get('formulas')
 locks=x.get('locks');sorts=x.get('sorts');aligns=x.get('aligns');places=x.get('places')
 fields={k for k in ('order','widths','hidden','names','formats','rules','formulas','locks','sorts','aligns','places') if k in x}
 if str(x.get('clear') or '').lower() in ('1','true','yes') or x.get('clear') is True:
  fields=None
 if order is not None and not isinstance(order,list):return 400,{'error':'並び(order)の指定が不正です。'}
 if widths is not None and not isinstance(widths,dict):return 400,{'error':'列幅(widths)の指定が不正です。'}
 if hidden is not None and not isinstance(hidden,list):return 400,{'error':'非表示列(hidden)の指定が不正です。'}
 if locks is not None and not isinstance(locks,list):return 400,{'error':'幅を固定する列(locks)の指定が不正です。'}
 owner=column_layout_owner(c,target,uid)
 ok,why=column_edit_check(level,owner,target)
 if not ok:return 403,{'error':why,'code':'column-edit'}
 n=set_column_layout(c,target,order or [],widths or {},uid,owner=owner,hidden=hidden or [],
                     names=names if isinstance(names,dict) else {},
                     formats=formats if isinstance(formats,dict) else {},
                     rules=rules if isinstance(rules,dict) else {},
                     formulas=formulas if isinstance(formulas,dict) else {},
                     locks=locks if isinstance(locks,list) else [],
                     sorts=sorts if isinstance(sorts,dict) else {},
                     aligns=aligns if isinstance(aligns,dict) else {},
                     places=places if isinstance(places,dict) else {},
                     fields=fields)
 return 200,{'ok':True,'target':target,'columns':n,'updated_by':uid,'scope':('personal' if owner else 'common'),
             'message':('自分だけの表示の並びを保存しました。' if owner else '表示の並びを保存しました。')}


def scope(c,x,level=''):
 """`POST /api/column-layout-master/scope`の本体（状態コード, 本文）。"""
 x=Body(_SPEC,dict(x));uid=request_user_id(x)
 target=x.text('target')
 if not target:return 400,{'error':'対象(target)を指定してください。'}
 if not uid:
  return 400,{'error':'利用者IDが分からないため、自分だけの設定は持てません。この端末のログインIDを取得できていない可能性があります。'}
 sc=x.text('scope').lower()
 if sc not in ('common','personal'):return 400,{'error':"scopeは'common'か'personal'を指定してください。"}
 ok,why=column_edit_check(level,uid,target)
 if not ok:return 403,{'error':why,'code':'column-edit'}
 personal=column_layout_scope_set(c,target,uid,sc=='personal',updated_by=uid)
 layout=column_layout_for(c,target,uid if personal else '')
 mine=column_layout_personal_targets(c,uid)
 return 200,dict(ok=True,target=target,scope=('personal' if personal else 'common'),personalTargets=mine,canPersonalize=True,
                 **column_edit_for_target(level,target),
                 message=('この一覧の列は、これから自分だけの設定になります。（いまの見え方を写してあるので、続きから直せます）'
                          if personal else
                          'この一覧の列は、みんなと同じ設定に戻りました。（自分だけの設定は消していないので、いつでも戻せます）'),
                 **layout)
