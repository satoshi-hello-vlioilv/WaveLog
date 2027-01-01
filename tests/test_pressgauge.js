/* test_pressgauge.js: 測った直後に画面を押しても、値は測った場所へ入り、押した物は効く（§9.890）。
   物差し: 転送から押すまでの間 × 押す物（項目・丈・欄・段）で、①値が元の場所に入った数 ②押した物が効いた数。
   人の押し方に合わせ、押してから離すまで90ミリ秒あける（そのあいだに転送が届くと、表が描き直される）。 */
'use strict';
const {run}=require('./lib/harness.js');
const EQ='テスト設備A',GAPS=[0,40,80,120,160,200,260,340];
run('test_pressgauge: 測った直後に押しても、値も押した物も失わない（§9.890）',async({page,rec,B,W,idle})=>{
 await page.addInitScript(e=>localStorage.setItem('AccessMeasurementConfiguredEquipment',e),EQ);
 await page.goto(B+'/',{waitUntil:'domcontentloaded'});await W.booted(page);await idle();
 const row=(await (await fetch(B+'/api/table?'+new URLSearchParams({db:'SIKALOTNOW',table:'仕掛',page:1,page_size:1,include_hidden:1,
  filters:JSON.stringify([{column:'設備名',op:'contains',value:EQ}])}))).json()).rows[0];
 await page.evaluate(R=>WL.records.openMeasurement(R),row);await idle();
 await page.evaluate(()=>{for(const [k,v] of [['horizontalCount','8'],['verticalCount','3']]){const h=document.getElementById(k);h.value=v;h.dispatchEvent(new Event('change',{bubbles:true}))}});await idle();
 const cdp=await page.context().newCDPSession(page);
 const key=o=>[cdp.send('Input.dispatchKeyEvent',{type:'keyDown',...o}),cdp.send('Input.dispatchKeyEvent',{type:'keyUp',...o})];
 const transfer=()=>[...[...'DT110+050.02'].flatMap(c=>key({key:c,text:c,unmodifiedText:c})),...key({key:'Tab',code:'Tab',windowsVirtualKeyCode:9})];
 const wait=ms=>new Promise(r=>setTimeout(r,ms));
 const mouse=(type,p)=>cdp.send('Input.dispatchMouseEvent',{type,x:p.x,y:p.y,button:'left',clickCount:1});
 const reset=async()=>{
  await page.evaluate(()=>{WL.measureSteps.go('2');const t=document.getElementById('measureType');t.value='板厚・板幅';t.dispatchEvent(new Event('change',{bubbles:true}));
   for(const k in S.measure.measurements)S.measure.measurements[k].forEach(r=>r.fill(''));
   Object.assign(S.measure.settings,{wStep:0,tStep:0,dimKey:'width'});
   const l=document.getElementById('lengthPos');l.selectedIndex=0;l.dispatchEvent(new Event('change',{bubbles:true}));document.getElementById('deviceInput').focus()});
  await idle()};
 const spot=q=>page.evaluate(q=>{const e=document.querySelector(q);e.scrollIntoView({block:'nearest'});const r=e.getBoundingClientRect();return {x:r.x+r.width/2,y:r.y+r.height/2}},q);
 const first=()=>page.evaluate(()=>S.measure.measurements.width.flatMap((r,i)=>r.flatMap((v,j)=>v?[`丈${i+1}の${j+1}条=${v}`]:[])).join(' ')||'なし');
 const FREEZE=ms=>page.evaluate(ms=>{setTimeout(()=>{const t=performance.now();while(performance.now()-t<ms);},0)},ms);
 const CASES=[
  ['項目（バリ）','[data-type-chip="バリ"]',()=>document.getElementById('measureType').value==='バリ'],
  ['丈2','[data-mx-len="1"]',()=>lengthIndex()===1],
  ['丈2の3条の欄','[data-mkey="width"][data-i="1"][data-j="2"]',()=>lengthIndex()===1&&S.measure.settings.wStep===2],
  ['確認の段','.mstep[data-mstep="3"]',()=>WL.measureSteps.current()==='3']];
 for(const [what,q,went] of CASES){
  const bad=[],lost=[];let n=0;
  for(const d of ['重い',...GAPS]){
   await reset();const p=await spot(q);n++;
   if(d==='重い'){await FREEZE(400);await Promise.all([...transfer(),mouse('mousePressed',p),mouse('mouseReleased',p)])}
   else{const sent=transfer();await wait(d);const a=mouse('mousePressed',p);await wait(90);await Promise.all([...sent,a,mouse('mouseReleased',p)])}
   await W.until(page,()=>S.measure.measurements.width.flat().some(Boolean),null,{ms:5000,what:'測った値が入る'});await idle();
   const v=await first();if(v!=='丈1の1条=50.02')bad.push(`${d}: ${v}`);
   if(!await page.evaluate(went))lost.push(d);
  }
  rec(`${what}を押しても、値は測った場所に入る`,!bad.length,`${n-bad.length}/${n} ${bad.join(' / ')}`);
  rec(`${what}を押したことが効く`,!lost.length,`${n-lost.length}/${n} ${lost.length?'効かない: '+lost.join('・'):''}`);
 }
 /* 矢印で条を送る前に届いていた値も、送る前の条へ入る。 */
 await reset();await FREEZE(400);await Promise.all([...transfer(),...key({key:'ArrowDown',code:'ArrowDown',windowsVirtualKeyCode:40})]);await W.until(page,()=>S.measure.measurements.width.flat().some(Boolean),null,{ms:5000,what:'↓ の前の値が入る'});await idle();
 rec('↓ の前に届いた値は、送る前の条に入る',await first()==='丈1の1条=50.02',await first());
 /* 押してから別の所で離したら、押したことにしない（今までどおり）。 */
 await reset();const a=await spot('[data-mx-len="1"]'),b=await spot('[data-mx-len="2"]');
 mouse('mousePressed',a);await Promise.all(transfer());await wait(150);await mouse('mouseReleased',b);await idle();
 rec('別の所で離したら、押したことにしない',await page.evaluate(()=>lengthIndex()===0));
 /* 描き直しが無ければ、押したのは1回だけ。 */
 await reset();await page.evaluate(()=>{window.__n=0;document.addEventListener('click',e=>{if(e.target.closest?.('[data-mx-len]'))window.__n++},true)});
 const c=await spot('[data-mx-len="1"]');await mouse('mousePressed',c);await wait(60);await mouse('mouseReleased',c);await idle();
 const plain=await page.evaluate(()=>{const n=window.__n;window.__n=0;return n});
 await reset();const t=transfer(),c2=await spot('[data-mx-len="1"]');mouse('mousePressed',c2);await Promise.all(t);await wait(120);await mouse('mouseReleased',c2);await idle();
 const redrawn=await page.evaluate(()=>window.__n);
 rec('押したのは1回と数える（描き直しの有無によらず）',plain===1&&redrawn===1,`ふつう ${plain}回・描き直し ${redrawn}回`);
},{mode:'edit',viewport:{width:1728,height:1030}});
