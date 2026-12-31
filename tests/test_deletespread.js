/* test_deletespread.js: 別の PC で消した記録を、手元の写しから共有へ戻さない（§9.878）。
   物差し: この PC に「送れた」記録がある。別の PC がそれを消したあと、この PC で一覧を開き・開き直したときの、共有と手元を見る。
     A＝消えたまま・手元の写しも片付く  B＝この PC で後から直していた分は送る  C＝データ引継ぎの「バックアップから消す」は手元に残し、送らない
     F＝一覧を開かずに、そのロットを開く道  G＝この PC のファイルにだけ残った行  H＝測定画面で開いている最中に消された  I＝跡を読めないとき
     D＝消した跡が無い（ファイルごと無くなった）なら送り直す（§9.621）  E＝消したあとに測り直した記録は、ふつうに届く */
'use strict';
const {run,HOME}=require('./lib/harness.js');
const path=require('path'),{DatabaseSync}=require('node:sqlite');
const EQ='テスト設備A',FILE=path.join(HOME,'db/records.sqlite3');
run('test_deletespread: 別の PC で消した記録を、手元の写しから戻さない（§9.878）',async({page,rec,B,W,idle})=>{
 const db=f=>{const c=new DatabaseSync(FILE);try{return f(c)}finally{c.close()}};
 const post=async(p,b)=>{const r=await fetch(B+p,{method:'POST',headers:{'Content-Type':'application/json'},body:JSON.stringify(b)});return{status:r.status,...await r.json()}};
 await page.addInitScript(e=>localStorage.setItem('AccessMeasurementConfiguredEquipment',e),EQ);
 const boot=async()=>{await page.goto(B+'/',{waitUntil:'domcontentloaded'});await W.booted(page);await idle()};
 const list=async()=>{await page.evaluate(()=>WL.records.openRecords('履歴'));await idle();await page.evaluate(()=>WL.records.syncPendingRecords({silent:true}));await idle();
  return page.evaluate(()=>document.getElementById('recordModal').textContent)};
 await boot();
 const id=k=>'DELSPREAD-'+k,T=m=>new Date(Date.now()-m*60000).toISOString();
 const mk=(k,at,extra={})=>({id:id(k),status:'完了',updatedAt:at,sharedAt:at,registeredEquipment:EQ,createdAt:T(90),createdPc:'SLIT2-PC',basic:{lotNo:'LOT-'+k,inspectionNo:'K',castingNo:'C'},
  settings:{operator:'網'},measurements:{width:[['101']]},syncState:{status:'synced',attempts:1},...extra});
 const share=(m,pc)=>{const s=JSON.stringify(m);return post('/api/measurement/backup',{id:m.id,equipment:EQ,lotNo:m.basic.lotNo,inspectionNo:'K',castingNo:'C',status:m.status,codec:'json-full-v32',payload:s,created_at:m.createdAt,updated_at_iso:m.updatedAt})};
 const local=k=>page.evaluate(i=>WL.records.reliableGet(i).then(m=>m&&{st:m.syncState?.status,v:m.measurements.width[0][0]}),id(k));
 const shared=k=>db(c=>{const r=c.prepare('SELECT [ペイロード] j FROM [Web測定バックアップ] WHERE [記録ID]=?').get(id(k));return r?JSON.parse(r.j).measurements.width[0][0]:null});
 const at=T(60);
 for(const k of ['A','B','C','D','E']){const m=mk(k,at);const r=await share(m);if(r.status!==200)throw Error(JSON.stringify(r));await page.evaluate(m=>WL.records.reliablePut(WL.measureView.ensureMeasureShape(m)),m)}
 rec('前提: 5件とも共有とこの PC にある',['A','B','C','D','E'].every(k=>shared(k)==='101'),'');
 /* 別の PC の操作。 */
 const gone=await post('/api/measurement/backup/delete',{ids:[id('A'),id('B'),id('E')]});
 await post('/api/measurement/backup/delete',{ids:[id('C')],sharedOnly:true});
 db(c=>c.prepare('DELETE FROM [Web測定バックアップ] WHERE [記録ID]=?').run(id('D')));
 rec('前提: 別の PC の削除が通った',gone.status===200&&gone.deleted===3,JSON.stringify(gone));
 /* この PC では B だけ、消される前に直していて、まだ送れていない。 */
 await page.evaluate(m=>WL.records.reliablePut(WL.measureView.ensureMeasureShape(m)),mk('B',T(1),{measurements:{width:[['直した']]},syncState:{status:'pending'}}));
 const again=mk('E',T(0),{measurements:{width:[['測り直し']]}});await share(again);
 let text=await list();
 rec('A: 別の PC で消した記録は、一覧を開いても共有に戻らない',shared('A')===null,String(shared('A')));
 rec('A: この PC の写しも片付く（消した記録が一覧に残らない）',!await local('A')&&!/LOT-A/.test(text),JSON.stringify(await local('A')));
 rec('B: この PC で後から直していた分は、消えずに共有へ届く',shared('B')==='直した',String(shared('B')));
 rec('C: 「バックアップから消す」で外した記録は、共有に戻らない',shared('C')===null,String(shared('C')));
 rec('C: この PC の記録は残る（あの画面は「端末内のデータは残ります」と言う）',(await local('C'))?.v==='101',JSON.stringify(await local('C')));
 const word=await page.evaluate(i=>{const r=document.querySelector(`#recordList .record-list-row[data-rec-id="${i}"]`);r?.scrollIntoView();const b=r?.querySelector('.record-sync-badge'),c=b?.parentElement;
  const lab=c?.querySelector('.rp-status-badge');if(lab)lab.textContent='測定値NG';
  return b&&{t:b.textContent,why:b.title,fit:b.getBoundingClientRect().right<=c.getBoundingClientRect().right+.5&&b.scrollWidth<=b.clientWidth+1}},id('C'));
 rec('C: 一覧の印は「共有なし」と言う（待っても送られないので「未同期」と言わない・欄に収まる・§9.879）',word?.t==='共有なし'&&/この PC にだけ/.test(word.why)&&word.fit,JSON.stringify(word));
 rec('D: 消した跡が無い記録は、いままでどおり送り直す（§9.621）',shared('D')==='101',String(shared('D')));
 rec('E: 消したあとに測り直した記録は、共有に在るまま',shared('E')==='測り直し',String(shared('E')));
 await boot();text=await list();
 rec('A: アプリを開き直しても戻らない',shared('A')===null&&!await local('A'),JSON.stringify([shared('A'),await local('A')]));
 rec('E: 測り直した記録を開くと、新しい中身が出る',await page.evaluate(i=>WL.records.latestRecordById(i).then(m=>m.measurements.width[0][0]),id('E'))==='測り直し','');
 /* 消した中身は、共有のファイルに残っている（取り違えて消したときに戻せる）。 */
 const trash=db(c=>c.prepare("SELECT count(*) n FROM sqlite_master WHERE name='Web測定の削除'").get().n?c.prepare('SELECT [更新端末名] pc,[ペイロード] j FROM [Web測定の削除] WHERE [記録ID]=?').get(id('A')):null);
 rec('消した記録の中身は、共有の「削除」の表に残る',!!trash&&JSON.parse(trash.j).measurements.width[0][0]==='101',JSON.stringify(trash)?.slice(0,60));
 rec('測り直した記録の「削除」の跡は消える',db(c=>c.prepare("SELECT count(*) n FROM sqlite_master WHERE name='Web測定の削除'").get().n?c.prepare('SELECT count(*) n FROM [Web測定の削除] WHERE [記録ID]=?').get(id('E')).n===0:false),'');
 const put=(k,m=mk(k,at))=>page.evaluate(m=>WL.records.reliablePut(WL.measureView.ensureMeasureShape(m)),m);
 const erase=k=>post('/api/measurement/backup/delete',{ids:[id(k)]});
 /* F: 一覧を開かずに、作業スケジュール・帳票からそのロットを開く道。 */
 await share(mk('F',at));await put('F');await erase('F');
 rec('F: 消した記録は、一覧を開かずに開いても古い中身が出ない',await page.evaluate(i=>WL.records.latestRecordById(i),id('F'))===null&&!await local('F'),JSON.stringify(await local('F')));
 /* H: 測定画面で開いている最中に消された。続きを入れれば残り、入れなければ片付く。 */
 for(const k of ['H','J']){const m=mk(k,at,{status:'編集中'});await share(m);await put(k,m)}
 await page.evaluate(async i=>{document.getElementById('recordModal').hidden=true;await WL.records.resumeRecordFromList(await WL.records.reliableGet(i))()},id('H'));await idle();
 await erase('H');await erase('J');
 await page.evaluate(()=>WL.records.mergedRecords());
 rec('H: 開いている最中に消された記録も、送り直して戻さない',shared('H')===null&&shared('J')===null,JSON.stringify([shared('H'),shared('J')]));
 await page.evaluate(()=>WL.records.saveLocal('編集中'));
 await W.poll(()=>shared('H'),v=>v!==null,8000,200);
 rec('H: その画面で保存すれば、共有に戻る（入れた分を失わない）',shared('H')==='101',String(shared('H')));
 await page.evaluate(()=>{document.getElementById('measureModal').hidden=true});
 /* G: 共有へ届かないあいだに、この PC のファイルへ保存していた行（サーバーは inShare:false と答える）。 */
 await share(mk('G',at));await put('G');
 let marks=[{id:id('G'),lotNo:'LOT-G',record_updated_at:at,updated_at:'',at:'2026-12-31 10:00:00',by:'',pc:'SLIT1-PC',sharedOnly:false}];
 await page.route('**/api/measurement/backup/summary',async r=>{const a=await r.fetch(),j=await a.json();
  j.items.forEach(x=>{if(x.id===id('G'))x.inShare=false});j.deleted=marks&&[...j.deleted,...marks];await r.fulfill({response:a,json:j})});
 await list();
 rec('G: 消した版がこの PC のファイルにだけ残っていれば、それも消える',shared('G')===null&&!await local('G'),JSON.stringify([shared('G'),await local('G')]));
 /* I: 跡を読めなければ、消したのか届いていないのか分からない。 */
 await share(mk('I',at));await put('I');await erase('I');marks=null;
 await list();
 rec('I: 跡を読めないあいだは、送り直しも片付けもしない',shared('I')===null&&(await local('I'))?.st==='synced',JSON.stringify([shared('I'),await local('I')]));
 marks=[];await list();
 rec('I: 読めるようになれば片付く',shared('I')===null&&!await local('I'),JSON.stringify(await local('I')));
},{mode:'edit',viewport:{width:1728,height:1030}});
