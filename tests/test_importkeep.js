/* test_importkeep.js: 別の PC の新しい版を取り込むとき、この PC でまだ送れていない入力を失わず、見ただけの記録を送り直さない（§9.874）。
   物差し: 共有の行を「別の PC が書いた版」に書き換えて開き、この PC の入力・共有の中身・共有の行を書いた PC がどうなったかを見る。 */
'use strict';
const {run,HOME}=require('./lib/harness.js');
const path=require('path'),{DatabaseSync}=require('node:sqlite');
const EQ='テスト設備A',FILE=path.join(HOME,'db/records.sqlite3'),WAY='/api/measurement/backup';
run('test_importkeep: 取り込みで未送信の入力を失わない・見ただけの記録を送り直さない（§9.874）',async({page,rec,B,W,idle})=>{
 const db=f=>{const c=new DatabaseSync(FILE);try{return f(c)}finally{c.close()}};
 await page.addInitScript(e=>localStorage.setItem('AccessMeasurementConfiguredEquipment',e),EQ);
 const boot=async()=>{await page.goto(B+'/',{waitUntil:'domcontentloaded'});await W.booted(page);await idle()};
 await boot();
 let refuse=()=>false;
 await page.route(u=>u.pathname===WAY,r=>r.request().method()==='POST'&&refuse(r.request().postDataJSON())?r.fulfill({status:503,contentType:'application/json',body:JSON.stringify({error:'共有につながりません'})}):r.continue());
 const put=(id,v,ago,send)=>page.evaluate(async([id,v,ago,send,eq])=>{const at=new Date(Date.now()-ago).toISOString();
  const m=WL.measureView.ensureMeasureShape({id,status:'編集中',updatedAt:at,createdAt:'2026-01-01T00:00:00.000Z',registeredEquipment:eq,
   basic:{lotNo:id,inspectionNo:'K',castingNo:'C'},settings:{},measurements:v?{width:[[v]]}:{},syncState:{status:send?'pending':'failed'}});
  await WL.records.reliablePut(m);if(send)WL.records.shareRecord(m)},[id,v,ago,send,EQ]);
 const local=id=>page.evaluate(id=>WL.records.reliableGet(id).then(m=>m&&{v:m.measurements?.width?.[0]?.[0]||'',st:m.syncState?.status}),id);
 const other=(id,v,ago)=>db(c=>{const r=c.prepare('SELECT * FROM [Web測定バックアップ] WHERE [記録ID]=?').get(id),at=new Date(Date.now()-ago).toISOString(),m=JSON.parse(r['ペイロード']);
  m.updatedAt=at;m.measurements={...m.measurements,width:[[v]]};
  c.prepare('UPDATE [Web測定バックアップ] SET [ペイロード]=?,[更新時刻ISO]=?,[更新者ID]=?,[更新端末名]=? WHERE [記録ID]=?').run(JSON.stringify(m),at,'田中','SLIT2-PC',id)});
 const shared=id=>db(c=>{const r=c.prepare('SELECT [更新端末名] p,[ペイロード] j FROM [Web測定バックアップ] WHERE [記録ID]=?').get(id);return r&&{pc:r.p,v:JSON.parse(r.j).measurements.width?.[0]?.[0]||''}});
 const kept=id=>db(c=>c.prepare("SELECT 1 FROM sqlite_master WHERE name='Web測定の控え'").get()?c.prepare('SELECT [ペイロード] j,[更新端末名] p,[取って代わった端末] b FROM [Web測定の控え] WHERE [記録ID]=?').all(id):[])
  .map(r=>({v:JSON.parse(r.j).measurements.width?.[0]?.[0]||'',pc:r.p,by:r.b}));
 const begin=async id=>{await put(id,'始め',90000,true);await W.poll(()=>local(id),x=>x?.st==='synced',8000)};
 const open=id=>page.evaluate(id=>WL.records.latestRecordById(id).then(m=>m.measurements?.width?.[0]?.[0]||''),id);
 const toasts=()=>page.evaluate(()=>[...document.querySelectorAll('#toastArea .toast')].map(e=>e.textContent).join('｜'));
 const J=JSON.stringify;

 await begin('IK-1');await put('IK-1','手元だけ',60000,false);other('IK-1','相手',1000);
 const got=await open('IK-1'),k1=kept('IK-1');
 rec('別の PC の新しい版を開く',got==='相手'&&(await local('IK-1')).v==='相手',J([got,await local('IK-1')]));
 rec('この PC でまだ送れていなかった入力が、控えに残る',k1.length===1&&k1[0].v==='手元だけ'&&k1[0].by==='SLIT2-PC',J(k1));
 rec('共有のいまの記録は、相手の版のまま',J(shared('IK-1'))===J({pc:'SLIT2-PC',v:'相手'}),J(shared('IK-1')));
 rec('控えに残したことと、比べる場所を知らせる',/この PC で入れた分を控えに残しました/.test(await toasts())&&/入れ替わり/.test(await toasts()),(await toasts()).slice(0,160));

 await begin('IK-2');other('IK-2','相手',2000);await open('IK-2');
 rec('見ただけの記録は「未送信」に数えない',(await local('IK-2')).st==='synced',J(await local('IK-2')));
 other('IK-2','相手の続き',500);
 await page.evaluate(()=>WL.records.syncPendingRecords({silent:true}));
 rec('見た後に相手が続きを書いても、送り直しで古い版へ戻さない',J(shared('IK-2'))===J({pc:'SLIT2-PC',v:'相手の続き'}),J(shared('IK-2')));
 rec('見ただけの記録の控えは出来ない',kept('IK-2').length===0,J(kept('IK-2')));

 await begin('IK-3');await put('IK-3','',60000,false);other('IK-3','相手',1000);await open('IK-3');
 rec('何も入れていない空の記録は、控えに残さない',kept('IK-3').length===0&&(await local('IK-3')).v==='相手',J([kept('IK-3'),await local('IK-3')]));

 await begin('IK-4');await put('IK-4','手元だけ',60000,false);other('IK-4','相手',1000);
 refuse=x=>x.aside===true;const g4=await open('IK-4');refuse=()=>false;
 rec('控えに残せないときは取り込まず、この PC の続きから開く',g4==='手元だけ'&&(await local('IK-4')).v==='手元だけ',J([g4,await local('IK-4')]));

 /* データ引継ぎの「バックアップから消す」で共有から外した記録は、この PC にしか無い（§9.879）。別の PC が同じロットを測り直した。 */
 const post=(p,b)=>fetch(B+p,{method:'POST',headers:{'Content-Type':'application/json'},body:J(b)});
 await begin('IK-5');await post(WAY+'/delete',{ids:['IK-5'],sharedOnly:true});await page.evaluate(()=>WL.records.mergedRecords());
 rec('前提: 共有から外した記録は、この PC にだけ残る',!shared('IK-5')&&(await local('IK-5'))?.st==='withdrawn',J([shared('IK-5'),await local('IK-5')]));
 await post(WAY,{id:'IK-5',equipment:EQ,lotNo:'IK-5',status:'編集中',codec:'json-full-v32',payload:J({id:'IK-5',status:'編集中',registeredEquipment:EQ,basic:{lotNo:'IK-5'},settings:{},measurements:{}}),created_at:'2026-02-02T00:00:00.000Z'});
 other('IK-5','測り直し',500);
 const g5=await open('IK-5'),k5=kept('IK-5');
 rec('共有から外した記録の中身は、測り直した記録を開いても失わない（控えに残る）',g5==='測り直し'&&k5.length===1&&k5[0].v==='始め',J([g5,k5]));
 rec('何を控えに残したかを、外した記録だと分かる字で知らせる',/共有から外していた記録を控えに残しました/.test(await toasts()),(await toasts()).slice(-170));
 rec('測り直した記録は「送れた」のまま',(await local('IK-5')).st==='synced'&&shared('IK-5').v==='測り直し',J([await local('IK-5'),shared('IK-5')]));

 /* 保存した直後、送り終える前に窓が閉じた。 */
 const row=(await (await fetch(B+'/api/table?'+new URLSearchParams({db:'SIKALOTNOW',table:'仕掛',page:1,page_size:1,include_hidden:1,filters:J([{column:'設備名',op:'contains',value:EQ}])}))).json()).rows[0];
 await page.evaluate(R=>WL.records.openMeasurement(R),row);await idle();
 const id=await page.evaluate(()=>S.measure.id);
 await W.poll(()=>local(id),x=>x?.st==='synced',8000);
 refuse=()=>true;
 await page.evaluate(()=>{S.measure.measurements.width=[['閉じる前']];return WL.records.saveLocal('編集中')});
 const mark=await page.evaluate(id=>new Promise(ok=>{const q=indexedDB.open('MeasurementLocal',1);q.onsuccess=()=>{const g=q.result.transaction('lots').objectStore('lots').get(id);g.onsuccess=()=>ok(g.result?.syncState?.status)}}),id);
 rec('送る前の版に「送れた」の印を付けない',mark!=='synced',String(mark));
 refuse=()=>false;await boot();
 const back=await W.poll(()=>shared(id),x=>x?.v==='閉じる前',8000);
 rec('窓を開き直すと、閉じる前の入力が共有へ届く',back?.v==='閉じる前',J(back));
},{mode:'edit',viewport:{width:1728,height:1030}});
