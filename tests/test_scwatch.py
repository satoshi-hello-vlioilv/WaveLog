#!/usr/bin/env python3
"""test_scwatch.py: 共有スケジュールの見張り(§9.188)

以前は**GETのたびに**共有ファイル全体のbackup()が走っていた。共有(Box等)
越しでは1回が数百msかかり、そのあいだ共有を掴むので他の端末の書込と
ぶつかる。改訂番号だけを見て、変わったときだけ写すようにした。

ここで固定するのは、崩れると**古い予定を見せ続ける**か**共有を掴み続ける**
ことになる次の点。
 1. 間隔の内側なら共有へ触らない(＝写しをそのまま使う)
 2. **共有ファイルの見かけが変わったら、間隔の内側でも写し直す**
    ——アプリの外から差し替えられることがある(検証用の種入れ・別ツール)。
    ここを時間だけで判断すると、テストの種入れが効かず、実機では
    「他のPCの変更が最大15秒来ない」ことになる
 3. 写した直後は休む(利用者の指示。更新が続くときに写し続けない)
 4. 見張らない設定では従来どおり毎回写す
 5. 共有が読めないときは**写しを使い続ける**(fail-open。画面を止めない)
"""
import sys,tempfile,time
from pathlib import Path
sys.path.insert(0,str(Path(__file__).resolve().parents[1]))
import os as _os; _os.environ.setdefault('WAVELOG_CORE_URL','http://127.0.0.1:5029')   # 共有の予定の取り直しは Rust の口（網が立てる入口・§9.726）
from backend import schedule_sync as ss
from backend.db_access import connect

R=[]
def rec(name,ok,detail=''):
 R.append((name,ok,detail))
 print(('PASS: ' if ok else 'FAIL: ')+name+((' -- '+str(detail)) if detail else ''))

def main():
 tmp=Path(tempfile.mkdtemp())
 share=tmp/'schedule.sqlite3';cache=tmp/'work'/'schedule.sqlite3'
 cache.parent.mkdir(parents=True,exist_ok=True)
 # 共有を1つ作る(改訂番号0)
 # 表を作る書き手は Rust（`schedule_cycle`）。ここは共有の見た目を作るだけなので、同じ形を試験側で用意する
 c=connect(share,False,'sqlite')
 c.cursor().execute('CREATE TABLE [スケジュールメタ] ([改訂番号] INTEGER, [最終更新者ID] TEXT, [最終更新日時] DATETIME)')
 c.cursor().execute("INSERT INTO [スケジュールメタ] VALUES (0,'',Now())");c.commit();c.close()
 ss.SCHEDULE_SHARE_PATH=share
 ss.SCHEDULE_CACHE_PATH=cache
 conf={'schedule_watch_enabled':'auto','schedule_watch_interval_sec':'60',
       'schedule_watch_pause_sec':'30'}
 ss.path_config_value=lambda k,d=None:conf.get(k,d)
 # 数えるために本物のコピーを包む
 calls={'n':0}
 real_connect=ss.connect
 def counting(path,ro=False,kind='sqlite'):
  if Path(path)==share:calls['n']+=1
  return real_connect(path,ro,kind)
 ss.connect=counting
 # 共有から写す回数は見張りの数える写した回数で見る（写す本体は Rust の口・§9.726。Python が共有を開く回数では数えられない）
 fetched=lambda:ss._watch_state()['fetches']
 try:
  ss.watch_reset()
  p,stale=ss.fetch_snapshot()
  rec('1回目は共有から写す',p==cache and not stale and fetched()>0,f'写した回数={fetched()}')

  before=fetched();opens=calls['n']
  for _ in range(5):ss.fetch_snapshot()
  rec('間隔の内側では共有へ触らない',fetched()==before and calls['n']==opens,f'{before}→{fetched()}')

  # 2) 外から共有を差し替えたら写し直す
  time.sleep(0.01)
  c=real_connect(share,False,'sqlite');c.execute(f'UPDATE [{ss.META_TABLE}] SET [改訂番号]=[改訂番号]+1,[最終更新者ID]=?',['other']);c.commit();c.close()
  before=fetched()
  ss.fetch_snapshot()
  rec('共有が差し替わったら間隔の内側でも写し直す',fetched()>before,f'{before}→{fetched()}')
  rec('写し直した内容が新しい',ss.local_revision()==1,ss.local_revision())

  # 3) 写した直後は休む
  st=ss.watch_status()
  rec('写した直後は休みに入る',(st['pausedForSec'] or 0)>0,st['pausedForSec'])
  rec('休み中の見張りは何もしない',ss.watch_check()=='paused')

  # 4) 見張らない設定では毎回写す
  conf['schedule_watch_enabled']='off'
  before=fetched()
  ss.fetch_snapshot();ss.fetch_snapshot()
  rec('見張らない設定では毎回写す',fetched()>=before+2,f'{before}→{fetched()}')
  conf['schedule_watch_enabled']='auto'

  # 5) 変化がなければ「same」で、写さない
  ss.watch_reset(paused_only=True)
  before=fetched()
  r=ss.watch_check()
  rec('変化がなければ写さない',r=='same' and fetched()==before,f'{r} / {before}→{fetched()}')

  # 5b) **改訂番号を上げずに中身が差し替わっても気づく**
  #     (検証用の種入れ・別のツールがこの形。ここを見落とすと、以後の読みは
  #      古い写しを最新だと思い込む)
  ss.watch_reset(paused_only=True)
  time.sleep(0.01)
  c=real_connect(share,False,'sqlite')
  c.execute(f'UPDATE [{ss.META_TABLE}] SET [最終更新者ID]=?',['外から'])
  c.commit();c.close()
  before=fetched()
  r=ss.watch_check()
  rec('改訂番号が同じでも見かけが変われば取り込む',r=='fetched',f'{r} / {before}→{fetched()}')

  # 6) 共有が読めなくても写しは使える
  ss.SCHEDULE_SHARE_PATH=tmp/'nope'/'schedule.sqlite3'
  ss.watch_reset(paused_only=True)
  rec('共有が読めないときは分からないと答える',ss.watch_check()=='unknown')
  ss.SCHEDULE_SHARE_PATH=share

  # 7) 間隔・休みはマスタで変えられる(再起動不要)
  conf['schedule_watch_interval_sec']='7';conf['schedule_watch_pause_sec']='0'
  rec('間隔と休みはマスタの値を読み直す',
      ss.watch_interval_sec()==7 and ss.watch_pause_sec()==0)
  conf['schedule_watch_interval_sec']='1'
  rec('短すぎる間隔は下限へ丸める',ss.watch_interval_sec()==5)
 # 共有の予定の場所を Rust へ預ける口（§9.733）。預けられること・無い入力は断ることを確かめる。
  ss._core_registered=False
  ss.register_core()
  rec('場所を Rust へ預けられる（register_core）',ss._core_registered is True)
  st,_h,raw=ss.core_call.call('POST','/__core/schedule/config',body=b'{}',headers={'Content-Type':'application/json'},timeout=10.0)
  rec('cache の無い預けは断る（400）',st==400,st)
 finally:
  ss.connect=real_connect
 ng=[n for n,ok,_ in R if not ok]
 print(f'\n=== SUMMARY ===\n{len(R)-len(ng)}/{len(R)} passed')
 return 1 if ng else 0

if __name__=='__main__':sys.exit(main())
