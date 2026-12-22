#!/usr/bin/env python3
"""test_displayrule.py: 表示ルールマスタ(§9.88 段4)のサーバ側

読み替えの**保存の仕方**を固定する（書き手は Rust の`column_prefs.rs`へ移した・§9.768。ここは凍結した Python 版の写しで
形を固定し、Rust との突き合わせは`test_columnprefs.py`）。判定そのものは画面側なので
(tests/test_colrule.js が見る)、ここは「壊れた入力で何が起きるか」に絞る。

ここで固定するのは、崩れると設定が黙って消える次の点。
 1. ルール名でまとめて全置換する(行の順序=評価順)
 2. **壊れた条件は1件だけ落とす**——1つの入力ミスでルール全体が消えると、
    利用者からは「保存したのに戻っている」としか見えない
 3. 空の行(条件も表示値も色も無い)は捨てる(評価順を乱さないため)
 4. 列レイアウトマスタの[読み替えルール]と往復する
 5. ルールを消しても列側の参照は残せる(無いルール名＝読み替えなし)
 6. 消す前に「どこで使っていたか」が分かる
 7. 行の中の「または」（`join:'or'`）が保存を往復し、並べ替えの判定も組で見る
 8. かっこの組（`kind:'group'`・2段まで）が保存を往復し、判定・見る列が中まで降りる
"""
import sys,tempfile
from pathlib import Path
sys.path.insert(0,str(Path(__file__).resolve().parents[1]))
from backend.db_access import connect
sys.path.insert(0,str(Path(__file__).resolve().parent/'lib'))
import list_read_oracle as mr  # 読む側も Rust へ移した（§9.780）
import column_layout_oracle as co2  # 列レイアウトの書き手も凍結した Python 版（§9.770）
import column_prefs_oracle as co  # 書き手は Rust へ移した（§9.768）。ここは凍結した Python 版で保存の仕方を固定する

R=[]
def rec(name,ok,detail=''):
 R.append((name,ok,detail))
 print(('PASS: ' if ok else 'FAIL: ')+name+((' -- '+str(detail)) if detail else ''))

def main():
 path=Path(tempfile.mkdtemp())/'t.sqlite3'
 with connect(path,False) as c:
  co.ensure_display_rule_table(c)
  co2.ensure_column_layout_table(c)

  cond=lambda op,val:{'left':{'kind':'self'},'op':op,'right':{'kind':'value','value':val}}

  # ---- 1) 全置換と評価順 ----
  n=co.set_display_rule(c,'有無',[
   {'conditions':[cond('eq','00')],'text':'なし','color':''},
   {'conditions':[cond('eq','01')],'text':'あり','color':'ok'},
  ],'t')
  rec('ルールを保存できる',n==2,n)
  rules=mr.display_rules(c)
  rec('保存した順に読み出せる',[r['text'] for r in rules['有無']]==['なし','あり'],
      [r['text'] for r in rules['有無']])
  rec('色も残る',rules['有無'][1]['color']=='ok')

  # 全置換: 入れ直すと前の行は残らない
  co.set_display_rule(c,'有無',[{'conditions':[cond('eq','9')],'text':'不明','color':''}],'t')
  rules=mr.display_rules(c)
  rec('全置換(前の行は残らない)',[r['text'] for r in rules['有無']]==['不明'],
      [r['text'] for r in rules['有無']])

  # ---- 2) 壊れた条件は1件だけ落とす ----
  co.set_display_rule(c,'混在',[
   {'conditions':[cond('eq','A'),
                  {'left':{'kind':'self'},'op':'そんな演算子は無い','right':{'kind':'value','value':'B'}},
                  {'op':'eq','right':{'kind':'value','value':'C'}},          # leftが無い
                  {'left':{'kind':'column','column':''},'op':'eq','right':{'kind':'value','value':'D'}}],
    'text':'残る','color':''},
  ],'t')
  got=mr.display_rules(c)['混在'][0]
  rec('壊れた条件だけを落とす',len(got['conditions'])==1,len(got['conditions']))
  rec('残った条件は正しい',got['conditions'][0]['right']['value']=='A')
  rec('行そのものは捨てない',got['text']=='残る')

  # ---- 2b) 式の条件と「=式」の表示値（§9.464、利用者の指示「文字列からの抽出や変換処理も」）----
  expr="num(extract([この列],'[0-9]+'))"
  long_text='='+'concat('+','.join(['[a]']*60)+')'
  co.set_display_rule(c,'式',[
   {'conditions':[{'left':{'kind':'calc','expr':expr},'op':'gt','right':{'kind':'value','value':'100'}},
                  {'left':{'kind':'calc','expr':'   '},'op':'notEmpty'}],     # 空の式 → この条件だけ落とす
    'text':long_text,'color':''},
  ],'t')
  got=mr.display_rules(c)['式'][0]
  rec('式の条件を保存できる（空の式の条件だけを落とす）',
      len(got['conditions'])==1 and got['conditions'][0]['left']=={'kind':'calc','expr':expr},
      got['conditions'])
  rec('「=」で始まる表示値は式の長さまで残す（120字で切らない）',got['text']==long_text,len(got['text']))

  # 色が選択肢に無ければ「色なし」へ倒す(保存を失敗させない)
  co.set_display_rule(c,'色',[{'conditions':[cond('eq','X')],'text':'x','color':'まぶしい'}],'t')
  rec('知らない色は色なしへ倒す',mr.display_rules(c)['色'][0]['color']=='')

  # ---- 3) 空の行は捨てる ----
  n=co.set_display_rule(c,'空',[
   {'conditions':[cond('eq','1')],'text':'A','color':''},
   {'conditions':[],'text':'','color':''},            # 完全に空 → 捨てる
   {'conditions':[],'text':'','color':'muted'},       # 既定行(色だけ) → 残す
   {'conditions':[],'text':'その他','color':''},      # 既定行(表示値だけ) → 残す
  ],'t')
  rec('空の行だけを捨てる',n==3,n)
  rows=mr.display_rules(c)['空']
  rec('条件が空の既定行は残る',[r['text'] for r in rows]==['A','','その他'],[r['text'] for r in rows])

  # ---- 4) 列レイアウトマスタとの往復 ----
  co2.set_column_layout(c,'list:X:T',['ロット番号','区分'],{},'t',
                       rules={'区分':'有無'})
  layout=mr.column_layout_for(c,'list:X:T')
  rec('列に読み替えルールを紐づけられる',layout['rules'].get('区分')=='有無',layout['rules'])
  rec('紐づけていない列は入らない','ロット番号' not in layout['rules'])

  # **要点**: 並びだけを送っても読み替えの指定は消えない(全置換の落とし穴)
  co2.set_column_layout(c,'list:X:T',['区分','ロット番号'],{},'t',
                       rules=layout['rules'])
  rec('並べ替えても読み替えの指定が残る',
      mr.column_layout_for(c,'list:X:T')['rules'].get('区分')=='有無')

  # ---- 5) 削除 ----
  used=co.display_rule_usage(c,'有無')
  rec('どこで使っているかが分かる',
      len(used)==1 and used[0]['column']=='区分' and used[0]['target']=='list:X:T',used)
  deleted=co.delete_display_rule(c,'有無')
  rec('ルールを消せる',deleted==1,deleted)
  rec('消したルールは読み出されない','有無' not in mr.display_rules(c))
  # **要点**: 参照が残っていても壊れない(無いルール名＝読み替えなし)
  rec('列側の参照は残る(一覧は出せる)',
      mr.column_layout_for(c,'list:X:T')['rules'].get('区分')=='有無')

  # ---- 7) 式が真なら・列の値（§9.474） ----
  n=co.set_display_rule(c,'式ルール',[
   {'conditions':[{'left':{'kind':'calc','expr':"len([この列]) > 3"},'op':'formula'}],'text':'長い','color':''},
   {'conditions':[{'left':{'kind':'self'},'op':'formula'}],'text':'捨てる','color':''},
  ],'t','shown')
  got=mr.display_rules(c).get('式ルール') or []
  rec('「式が真なら」は右辺なしで保存できる',
      len(got)>=1 and got[0]['conditions']==[{'left':{'kind':'calc','expr':'len([この列]) > 3'},'op':'formula'}],got[:1])
  rec('「式が真なら」は左辺が式でなければ落とす（その条件だけ）',
      len(got)==2 and got[1]['conditions']==[],got[1:] )
  opts=mr.display_rule_options(c)
  rec('列の値（表示の値）をルールごとに保存して読み返せる',opts.get('式ルール',{}).get('self')=='shown',opts)
  co.set_display_rule(c,'式ルール',[{'conditions':[],'text':'x','color':''}],'t')
  rec('列の値を渡さなければ元のデータ（今までどおり）',mr.display_rule_options(c).get('式ルール',{}).get('self')=='raw')
  rec('式の上限は画面と同じ2000字',mr.RULE_EXPR_MAX==2000)

  # ---- 7) 行の中の「または」（利用者の指示「OR条件も追加で組み込めるように」） ----
  # 条件の`join:'or'`から新しい組。行が当たるのは**どれか1つの組の条件がすべて**当たるとき
  # （「かつ」を先にまとめる）。保存で印が落ちると、組が「かつ」でつながって当たる行が黙って変わる。
  from backend.sort_order import rule_match,rule_groups
  orc=lambda op,val,j=None:dict(cond(op,val),**({'join':j} if j else {}))
  kc=lambda op,val,j=None:dict({'left':{'kind':'column','column':'K'},'op':op,'right':{'kind':'value','value':val}},**({'join':j} if j else {}))
  co.set_display_rule(c,'または',[{'conditions':[orc('eq','1'),kc('eq','x'),kc('startsWith','y','or')],'text':'当','color':''},
                                   {'conditions':[],'text':'他','color':''}],'t')
  got=mr.display_rules(c)['または']
  rec('「または」の印が保存を往復する（先頭は持たない）',
      [x.get('join','and') for x in got[0]['conditions']]==['and','and','or'],got[0]['conditions'])
  hit=lambda row:(rule_match(got,row,'W') or {}).get('text')
  seen=[hit({'W':'1','K':'x'}),hit({'W':'1','K':'q'}),hit({'W':'9','K':'yy'}),hit({'W':'9','K':'x'})]
  rec('並べ替え（サーバー）の判定: (W=1 かつ K=x) または K が y で始まる',seen==['当','他','当','他'],seen)
  rec('組の区切りは「または」の条件から',[len(g) for g in rule_groups(got[0]['conditions'])]==[2,1])
  # 組の頭が壊れていて落ちたら、次に残る条件が頭を継ぐ（前の組へ「かつ」でつながらない）。
  kept=mr.normalize_rule_conditions([orc('eq','1'),dict(orc('nope','x'),join='or'),kc('eq','z')])
  rec('壊れて落ちた組の頭は、次の条件が継ぐ',[x.get('join','and') for x in kept]==['and','or'],kept)
  rec('先頭の条件に付いた「または」は捨てる（もし）',
      'join' not in mr.normalize_rule_conditions([orc('eq','1','or')])[0])

  # ---- 8) かっこ（利用者の指示「かっこも入れられるようにしたい」） ----
  # 条件の代わりに組 {'kind':'group','conditions':[…]} を置ける。中も同じ決まり、組の中に組も（2段まで）。
  from backend.sort_order import rule_leaves
  grp=lambda cs,j=None:dict({'kind':'group','conditions':cs},**({'join':j} if j else {}))
  vc=lambda op,val,j=None:dict({'left':{'kind':'column','column':'V'},'op':op,'right':{'kind':'value','value':val}},**({'join':j} if j else {}))
  P3=[orc('eq','1'),grp([kc('eq','x'),grp([vc('eq','a'),vc('eq','b','or')])],'or')]
  co.set_display_rule(c,'かっこ',[{'conditions':P3,'text':'当','color':''}],'t')
  got=mr.display_rules(c)['かっこ']
  rec('かっこの組が保存を往復する（2段の入れ子まで）',got[0]['conditions']==P3,got[0]['conditions'])
  hit=lambda row:(rule_match(got,row,'W') or {}).get('text','-')
  seen=[hit({'W':'1'}),hit({'W':'9','K':'x','V':'a'}),hit({'W':'9','K':'x','V':'c'}),hit({'W':'9','K':'q','V':'a'})]
  rec('並べ替え（サーバー）の判定: W=1 または (K=x かつ (V=a または V=b))',seen==['当','当','-','-'],seen)
  rec('見る列はかっこの中まで数える',sorted({x['left'].get('column','') for x in rule_leaves(P3)})==['','K','V'])
  flat=mr.normalize_rule_conditions([grp([grp([grp([vc('eq','a'),vc('eq','b','or')])])])])
  rec('3段より深いかっこは中の条件を平らに並べる（捨てない）',
      len(rule_leaves(flat))==2 and flat[0]['kind']=='group' and flat[0]['conditions'][0]['kind']=='group',flat)
  rec('空のかっこは保存しない',mr.normalize_rule_conditions([orc('eq','1'),grp([])])==[orc('eq','1')])

  # ---- 6) 名前まわり ----
  try:
   co.set_display_rule(c,'   ',[{'conditions':[],'text':'x','color':''}],'t')
   rec('空のルール名は弾く',False,'例外が出なかった')
  except ValueError:
   rec('空のルール名は弾く',True)
  rec('無いルールを消してもエラーにしない',co.delete_display_rule(c,'存在しない')==0)


 # ---- §9.581 数の読み方（サーバー側） ----
 # 画面の`WL.formula.looseNum`と同じ決まり。3桁区切りは正しい位置のときだけ・字の全体だけを読む。
 from backend import sort_order as so
 from backend import filter_sql as tb
 nums=[('1,200',1200.0),('12.50',12.5),('+5',5.0),('.5',0.5),('1,2',None),('12,00',None),('1,2,3',None),
       ('010',10.0),('-1,500',-1500.0),('12A',None),('2026-10-11',None)]
 badn=[f'{v!r}→{so.num_of(v)!r}' for v,w in nums if so.num_of(v)!=w]
 rec('サーバーの num_of は画面と同じ読み方',not badn,' / '.join(badn))
 # 表示ルールの大小は空欄を比べない（画面の`WL.formula.ordered`と同じ）。
 lt=lambda L,R:so.rule_test({'left':{'kind':'self'},'op':'lt','right':{'kind':'value','value':R}},{'x':L},'x')
 rec('空欄は「より小さい」に当たらない',not lt('','5') and not lt('  ','5') and lt('3','5') and lt('1,200','2,000'))
 # 式を使う表示ルールは、サーバーでは表示の値を作れない（作れないと言う）。
 rec('式を使う表示ルールを見分ける',
     so.rules_need_formula([{'conditions':[{'left':{'kind':'calc','expr':'1'},'op':'formula'}]}])
     and so.rules_need_formula([{'conditions':[],'text':'=[x]*2'}])
     and so.rules_need_formula([{'conditions':[{'left':{'kind':'self'},'op':'gt','right':{'kind':'calc','expr':'1'}}]}])
     and not so.rules_need_formula([{'conditions':[{'left':{'kind':'self'},'op':'gt','right':{'kind':'value','value':'3'}}],'text':'大'}]))
 # 一覧の絞り込みの大小（`NumOf()`・接続が登録する）。'1,200'＞1000、空欄・字の混じりは当たらない。
 with tempfile.TemporaryDirectory() as td:
  with connect(Path(td)/'f.sqlite3') as fc:
   fc.execute('create table t(x)')
   def hit(v,op,lim):
    fc.execute('delete from t');fc.execute('insert into t values(?)',(v,))
    parts,params=tb.build_filter_where([{'column':'x','op':op,'value':lim}])
    return bool(fc.execute('select count(*) from t where '+' and '.join(parts),params).fetchone()[0])
   fcases=[('1,200','gt','1000',True),('','lt','5',False),('12A','gt','10',False),('2026-10-11','gt','100',False),
           ('1,200','lt','5',False),('-1,500','lt','-1000',True),(1200,'gte','1,200',True),('5','lt','abc',False)]
   badf=[f'{v!r} {op} {lim}' for v,op,lim,w in fcases if hit(v,op,lim)!=w]
   rec('一覧の絞り込みの大小は字の全体を数として読む',not badf,' / '.join(badf))

 bad=[r for r in R if not r[1]]
 print('\n=== SUMMARY ===')
 print(f'{len(R)-len(bad)}/{len(R)} passed')
 for n,_ok,d in bad:print(' -',n,d)
 return 1 if bad else 0

if __name__=='__main__':
 sys.exit(main())
