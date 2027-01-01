/* test_livesave.js: 続けて測っている最中に画面が落ちても、測った値が残る（§9.889）。
   物差し: 1.5秒（落ち着いたとみなす間隔）より短い間隔で測り続け、最後の1点の直後に画面を読み直して、残った点の数。
   直す前は、1秒おきの15点が 0/15（2.5秒おきなら 5/5）。 */
'use strict';
const {run}=require('./lib/harness.js');
const EQ='テスト設備A';
run('test_livesave: 続けて測っている最中に落ちても値が残る（§9.889）',async({page,rec,B,W,idle})=>{
 await page.addInitScript(e=>localStorage.setItem('AccessMeasurementConfiguredEquipment',e),EQ);
 const puts=[];page.on('request',r=>{if(r.method()==='POST'&&/\/backup(\/|$|\?)/.test(new URL(r.url()).pathname))puts.push(new URL(r.url()).pathname+' '+Date.now())});
 const boot=async()=>{await page.goto(B+'/',{waitUntil:'domcontentloaded'});await W.booted(page);await idle()};
 await boot();
 const rows=(await (await fetch(B+'/api/table?'+new URLSearchParams({db:'SIKALOTNOW',table:'仕掛',page:1,page_size:3,include_hidden:1,
  filters:JSON.stringify([{column:'設備名',op:'contains',value:EQ}])}))).json()).rows;
 const open=async row=>{
  await page.evaluate(R=>WL.records.openMeasurement(R),row);await idle();
  await page.evaluate(()=>{const h=document.getElementById('horizontalCount');h.value='20';h.dispatchEvent(new Event('change',{bubbles:true}))});await idle();
  await page.evaluate(()=>WL.measureSteps.go('2'));await idle();
  await page.evaluate(()=>{const el=document.getElementById('measureType');el.value='板厚・板幅';el.dispatchEvent(new Event('change',{bubbles:true}))});await idle();
  await page.evaluate(()=>WL.autoSave.now());await idle();
  return page.evaluate(()=>S.measure.id);
 };
 /* 間隔そのものを確かめる試験なので、時間で待つ。 */
 const send=async(n,gap)=>{for(let i=1;i<=n;i++){const t=Date.now();await page.keyboard.type('DT110+050.'+String(i).padStart(2,'0'));await page.keyboard.press('Tab');
  await new Promise(r=>setTimeout(r,Math.max(0,gap-(Date.now()-t))))}};
 const left=id=>page.evaluate(async id=>{const r=await WL.records.reliableGet(id);return r?{n:r.measurements.width[0].filter(Boolean).length,last:r.measurements.width[0].filter(Boolean).pop(),sync:r.syncState?.status,status:r.status}:{n:0}},id);

 const a=await open(rows[0]);await send(8,700);await boot();
 const ra=await left(a);
 rec('0.7秒おきに8点測り、直後に落ちても8点とも残る',ra.n===8&&ra.last==='50.08',JSON.stringify(ra));
 const sent=await W.until(page,async id=>(await WL.records.reliableGet(id))?.syncState?.status==='synced',a);
 rec('開き直したあと、残った分が自動で共有へ送られる',sent!==false&&(await left(a)).n===8&&ra.status==='編集中',JSON.stringify(await left(a)));

 const b=await open(rows[1]);const from=puts.length,t0=Date.now();
 const max=await page.evaluate(()=>WL.autoSave.maxMs?.()||0);
 await send(Math.ceil((max+2500)/700),700);
 rec('続けて測っていても、決めた間隔で共有へ送る',max>0&&puts.length>from,`上限 ${max}ms・${((Date.now()-t0)/1000).toFixed(1)}秒のあいだに ${puts.length-from}回`);
 rec('打つたびには送らない',puts.length-from<=4,String(puts.length-from));
 await W.until(page,()=>/DBへ保存済み/.test(document.getElementById('localState').textContent));
 const rb=await left(b);
 rec('落ち着いたら全部が共有へ送り終わる',rb.n===Math.min(20,Math.ceil((max+2500)/700))&&rb.sync==='synced',JSON.stringify(rb));

 /* 消した記録を、先に予約した保存が戻さない。 */
 await send(1,0);await page.evaluate(()=>WL.autoSave.cancel());
 await page.evaluate(id=>WL.records.reliableDelete(id),b);
 await page.evaluate(()=>{document.getElementById('measureModal').hidden=true});
 await new Promise(r=>setTimeout(r,700));
 rec('消した記録は戻らない',(await left(b)).n===0,JSON.stringify(await left(b)));
},{mode:'edit',viewport:{width:1728,height:1030}});
