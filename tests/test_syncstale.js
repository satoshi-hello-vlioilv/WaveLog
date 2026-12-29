/* test_syncstale.js: 未送信の測定データを送り直しているあいだに直した・消した分が、送り直しに負けない（§9.873）。
   物差し: 送り直しの1件目を止めておき、そのあいだに人が直す・消す。全部済んだあと、この端末と共有の両方に人の最後の操作が残っているか。
     a＝送っている最中に直した記録／b＝順番を待つあいだに直して送れた記録／c＝順番を待つあいだに消した記録／d＝触らなかった記録（対照）／e＝送っている最中に消した記録 */
'use strict';
const {run}=require('./lib/harness.js');
const EQ='テスト設備A',WAY='/api/measurement/backup';
run('test_syncstale: 送り直しは、あとから直した・消した分を古い中身へ戻さない（§9.873）',async({page,rec,B,W,idle})=>{
 await page.addInitScript(e=>localStorage.setItem('AccessMeasurementConfiguredEquipment',e),EQ);
 await page.goto(B+'/',{waitUntil:'domcontentloaded'});await W.booted(page);await idle();
 const ids=['a','b','c','d'].map(k=>`STALE-${k}`),[a,b,c,d]=ids;
 /* aとeの最初の送信だけ、合図まで止める。 */
 const e='STALE-e',gates={};for(const id of [a,e]){let open;gates[id]={gate:new Promise(ok=>{open=ok}),held:0,open:()=>open()}}
 await page.route(u=>u.pathname===WAY,async route=>{
  const x=route.request().method()==='POST'?route.request().postDataJSON():null;
  const g=x&&gates[x.id];if(g&&!g.held++)await g.gate;
  await route.continue();
 });
 await page.evaluate(async([ids,eq])=>{
  const at=new Date(Date.now()-60000).toISOString();
  for(const id of ids)await WL.records.reliablePut(WL.measureView.ensureMeasureShape({id,status:'編集中',updatedAt:at,createdAt:at,registeredEquipment:eq,
   basic:{lotNo:id,inspectionNo:'K',castingNo:'C'},settings:{},measurements:{width:[['前']]},syncState:{status:'pending'}}));
  window.__done=WL.records.syncPendingRecords({silent:true});
 },[ids,EQ]);
 await W.poll(()=>gates[a].held,n=>n>0,8000);
 rec('前提: 送り直しの1件目が送っている途中で止まっている',gates[a].held===1,String(gates[a].held));
 /* 人が直す: 端末に保存してから送る（画面の保存と同じ順）。 */
 const edit=(id,v)=>page.evaluate(async([id,v])=>{const m=await WL.records.reliableGet(id);m.measurements.width=[[v]];m.updatedAt=new Date().toISOString();await WL.records.reliablePut(m);WL.records.shareRecord(m)},[id,v]);
 const local=id=>page.evaluate(id=>WL.records.reliableGet(id).then(m=>m&&{v:m.measurements.width[0][0],st:m.syncState?.status}),id);
 const shared=async id=>{const r=await (await fetch(`${B}${WAY}/get?id=${encodeURIComponent(id)}`)).json();return r.item?JSON.parse(r.item.payload).measurements.width[0][0]:null};
 await edit(b,'後');
 await W.poll(()=>shared(b),v=>v==='後',8000);
 rec('前提: 待っているあいだに直した記録は、いったん共有に届いている',await shared(b)==='後',String(await shared(b)));
 await page.evaluate(id=>WL.records.reliableDelete(id),c);
 await edit(a,'後');
 gates[a].open();await page.evaluate(()=>window.__done);await idle();
 const settled=async id=>W.poll(()=>local(id),x=>!x||x.st==='synced',8000);
 const at=await settled(a),bt=await settled(b),ct=await local(c),dt=await settled(d);
 rec('送っている最中に直した分が、この端末に残る',at?.v==='後',JSON.stringify(at));
 rec('送っている最中に直した分が、共有にも届く',await W.poll(()=>shared(a),v=>v==='後',8000)==='後',String(await shared(a)));
 rec('順番を待つあいだに直した分が、この端末に残る',bt?.v==='後',JSON.stringify(bt));
 rec('順番を待つあいだに直した分が、共有にも残る',await shared(b)==='後',String(await shared(b)));
 rec('順番を待つあいだに消した記録が、この端末に戻らない',ct===null,JSON.stringify(ct));
 rec('順番を待つあいだに消した記録を、共有へ送らない',await shared(c)===null,String(await shared(c)));
 rec('触らなかった記録は、今までどおり送れている',dt?.st==='synced'&&await shared(d)==='前',JSON.stringify([dt,await shared(d)]));
 rec('全部が送れた印になる（未送信に残らない）',[at,bt,dt].every(x=>x?.st==='synced'),JSON.stringify([at?.st,bt?.st,dt?.st]));
 await page.evaluate(async([id,eq])=>{const at=new Date().toISOString(),m=WL.measureView.ensureMeasureShape({id,status:'編集中',updatedAt:at,createdAt:at,registeredEquipment:eq,
  basic:{lotNo:id,inspectionNo:'K',castingNo:'C'},settings:{},measurements:{width:[['前']]}});await WL.records.reliablePut(m);WL.records.shareRecord(m)},[e,EQ]);
 await W.poll(()=>gates[e].held,n=>n>0,8000);
 await page.evaluate(id=>WL.records.reliableDelete(id),e);
 const sent=page.waitForResponse(r=>r.url().endsWith(WAY)&&r.request().method()==='POST'&&r.request().postDataJSON()?.id===e);
 gates[e].open();await sent;await idle();
 const es=await W.poll(()=>shared(e),v=>v===null,8000),el=await local(e);
 rec('送っている最中に消した記録が、この端末にも共有にも戻らない',es===null&&el===null,JSON.stringify([el,es]));
},{mode:'edit',viewport:{width:1728,height:1030}});
