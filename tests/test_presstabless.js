/* test_presstabless.js: 確定（Tab）の届かない転送の直後に画面を押しても、値を失わない（§9.891）。
   日本語入力が Tab を横取りする PC などでは、字が0.22秒止まったのを見て受ける。その前に押した場面を数える。
   物差し: 転送から押すまでの間 × 押す物で、①値が測った場所に（欠けずに）入った数 ②押した物が効いた数。 */
'use strict';
const {run}=require('./lib/harness.js');
const EQ='テスト設備A',GAPS=['途中',0,60,120,180];
run('test_presstabless: Tab の届かない転送の直後に押しても、値を失わない（§9.891）',async({page,rec,B,W,idle})=>{
 await page.addInitScript(e=>localStorage.setItem('AccessMeasurementConfiguredEquipment',e),EQ);
 await page.goto(B+'/',{waitUntil:'domcontentloaded'});await W.booted(page);await idle();
 const rows=(await (await fetch(B+'/api/table?'+new URLSearchParams({db:'SIKALOTNOW',table:'仕掛',page:1,page_size:40,include_hidden:1,
  filters:JSON.stringify([{column:'設備名',op:'contains',value:EQ}])}))).json()).rows;
 const cdp=await page.context().newCDPSession(page);
 const chars=t=>[...t].flatMap(c=>{const o={key:c,text:c,unmodifiedText:c};return [cdp.send('Input.dispatchKeyEvent',{type:'keyDown',...o}),cdp.send('Input.dispatchKeyEvent',{type:'keyUp',...o})]});
 const wait=ms=>new Promise(r=>setTimeout(r,ms));
 const mouse=(type,p)=>cdp.send('Input.dispatchMouseEvent',{type,x:p.x,y:p.y,button:'left',clickCount:1});
 const spot=q=>page.evaluate(q=>{const r=document.querySelector(q).getBoundingClientRect();return {x:r.x+r.width/2,y:r.y+r.height/2}},q);
 const shut=()=>document.getElementById('measureModal').hidden;
 const CASES=[
  ['丈2','[data-mx-len="1"]',()=>lengthIndex()===1],
  ['項目（バリ）','[data-type-chip="バリ"]',()=>document.getElementById('measureType').value==='バリ'],
  ['保存して一覧へ','#saveDraft',shut],['×','#closeModal',shut]];
 let at=0;
 for(const [what,q,went] of CASES){
  const bad=[],lost=[];
  for(const d of GAPS){
   await page.evaluate(R=>WL.records.openMeasurement(R),rows[at++%rows.length]);await idle();
   const id=await page.evaluate(()=>{WL.measureSteps.go('2');const t=document.getElementById('measureType');t.value='板厚・板幅';t.dispatchEvent(new Event('change',{bubbles:true}));
    document.getElementById('deviceInput').focus();return S.measure.id});await idle();
   const p=await spot(q);
   if(d==='途中'){         /* 押して離すあいだに、残りの字が届く */
    const a=chars('DT110+05'),b=mouse('mousePressed',p),c=chars('0.0');await wait(60);await Promise.all([...a,b,...c,mouse('mouseReleased',p),...chars('2')]);
   }else{const a=chars('DT110+050.02');await wait(d);const b=mouse('mousePressed',p);await wait(60);await Promise.all([...a,b,mouse('mouseReleased',p)])}
   if(!await W.until(page,went,null,{ms:1500,what:what+'を押したことが効く'}))lost.push(d);
   await idle();
   const v=await page.evaluate(async id=>{const r=document.getElementById('measureModal').hidden?await WL.records.reliableGet(id):S.measure;
    return (r.measurements?.width||[]).flatMap((x,i)=>x.flatMap((v,j)=>v?[`丈${i+1}の${j+1}条=${v}`]:[])).join(' ')||'なし'},id);
   if(v!=='丈1の1条=50.02')bad.push(`${d}: ${v}`);
   if(!await page.evaluate(shut)){await page.evaluate(()=>document.getElementById('saveDraft').click());await W.until(page,shut,null,{ms:5000,what:'測定画面を閉じる'});await idle()}
  }
  rec(`${what}を押しても、値は測った場所に残る`,!bad.length,`${GAPS.length-bad.length}/${GAPS.length} ${bad.join(' / ')}`);
  rec(`${what}を押したことが効く`,!lost.length,`${GAPS.length-lost.length}/${GAPS.length} ${lost.length?'効かない: '+lost.join('・'):''}`);
 }
 /* 受けていないときは、今までどおりその場で動く。 */
 await page.evaluate(R=>WL.records.openMeasurement(R),rows[at%rows.length]);await idle();
 rec('転送を受けていないときは、押したその場で動く',await page.evaluate(()=>{WL.measureSteps.go('2');document.querySelector('[data-mx-len="1"]').click();return lengthIndex()===1}));
},{mode:'edit',viewport:{width:1728,height:1030}});
