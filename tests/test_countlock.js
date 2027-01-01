/* test_countlock.js: 丈数・条数を減らして、入れた値を画面から消さない（§9.887）。
   物差し: 項目×（丈数・条数）の16通りで、いちばん奥に値を1つ入れてから数を減らし、断られた数（前は 7/16）。 */
'use strict';
const {run}=require('./lib/harness.js');
const EQ='テスト設備A';
run('test_countlock: 丈数・条数を減らして値を消さない（§9.887）',async({page,rec,B,W,idle})=>{
 await page.addInitScript(e=>localStorage.setItem('AccessMeasurementConfiguredEquipment',e),EQ);
 await page.goto(B+'/',{waitUntil:'domcontentloaded'});await W.booted(page);await idle();
 const row=(await (await fetch(B+'/api/table?'+new URLSearchParams({db:'SIKALOTNOW',table:'仕掛',page:1,page_size:1,include_hidden:1,
  filters:JSON.stringify([{column:'設備名',op:'contains',value:EQ}])}))).json()).rows[0];
 await page.evaluate(R=>WL.records.openMeasurement(R),row);await idle();
 /* 空にしてから、数を大きくして奥に1つ入れ、減らす。 */
 const shrink=(key,kind,{at='last',to}={})=>page.evaluate(({key,kind,at,to})=>{
  const m=S.measure,piece=key==='verticalCount',big=piece?4:6;
  Object.values(m.measurements).forEach(a=>a.forEach(r=>r.fill('')));
  m.product.rows.forEach((r,i)=>{m.product.rows[i]=WL.measureView.blankProductRow()});
  const grew=WL.designFix.set(key,big).ok,i=at==='last'?big-1:0;
  if(kind==='product')m.product.rows[i].wallThickness='9.9';
  else if(kind)m.measurements[kind][piece?i:0][piece?0:i]=kind==='flatness'?'〇':'1.23';
  WL.measureInput.renderMeasureGrid();
  const r=WL.designFix.set(key,to||(piece?2:3));
  return {grew,ok:r.ok,why:r.why||'',now:Number(document.getElementById(key).value),big};
 },{key,kind,at,to});
 const STRIP=['width','lateral','burr','telescope','offset','flatness','comments'],PIECE=['thickness',...STRIP,'product'];
 const lost=[];
 for(const [key,kinds] of [['horizontalCount',STRIP],['verticalCount',PIECE]])for(const k of kinds){
  const r=await shrink(key,k);if(!r.grew||r.ok||r.now!==r.big||!r.why)lost.push(key+':'+k+JSON.stringify(r));
 }
 rec('入れた値が見えなくなる減らし方は、どの項目でも断る（16通り）',!lost.length,lost.join(' ')||'16/16');
 const fl=await shrink('horizontalCount','flatness');
 rec('断る字が、どこの何が見えなくなるかを言う',/フラットネス（6条目）/.test(fl.why),fl.why);
 const near=await shrink('horizontalCount','flatness',{at:'first'}),pr=await shrink('verticalCount','product',{at:'first'});
 rec('見えなくなる値が無ければ減らせる（フラットネス・丈ごとの記録）',near.ok&&near.now===3&&pr.ok&&pr.now===2,JSON.stringify([near,pr]));
 const up=await shrink('horizontalCount','flatness',{to:8});
 rec('増やすのは止めない（フラットネスだけのとき）',up.ok&&up.now===8,JSON.stringify(up));

 /* 表の欄から人が減らす道でも同じ。断った字はトーストに出る。 */
 await shrink('horizontalCount','flatness');await page.evaluate(()=>WL.designFix.paint());
 await page.evaluate(()=>{const el=document.querySelector('[data-dfx-in="horizontalCount"]');el.value='2';el.dispatchEvent(new Event('change',{bubbles:true}))});
 const shown=await W.until(page,()=>[...document.querySelectorAll('body *')].some(e=>!e.children.length&&/条数を 2 にすると、フラットネス（6条目）/.test(e.textContent)));
 rec('設計値の表で減らしても断り、理由を出す',shown!==false&&await page.evaluate(()=>document.getElementById('horizontalCount').value==='6'));

 /* 仕掛の行が後から届いて、設計の数へそろえる道。 */
 const late=await page.evaluate(()=>{const m=S.measure;m.settings.designFix={};m.product.rows[3].wallThickness='9';
  const v=document.getElementById('verticalCount');v.value='4';m.settings.verticalCount=4;
  WL.designFix.fromSource();return [document.getElementById('horizontalCount').value,v.value]});
 rec('仕掛の行が後から届いても、値の在る丈・条を隠さない',late.join()==='6,4',late.join());

 /* 値を消したら、その場で変えられる（前は保存するまで断り続けた）。 */
 const freed=await page.evaluate(()=>{const m=S.measure;Object.values(m.measurements).forEach(a=>a.forEach(r=>r.fill('')));
  m.measurements.width[0][0]='50.10';WL.measureView.collect();
  const no=WL.designFix.set('horizontalCount',5).ok;m.measurements.width[0][0]='';WL.measureInput.renderMeasureGrid();
  return [no,WL.designFix.set('horizontalCount',5).ok]});
 rec('「値を消すと変えられます」のとおり、消したらその場で変えられる',freed.join()==='false,true',freed.join());

 /* 何も入れていなければ、どの項目を開いたあとでも減らせる（既定の値を「入っている」と数えない）。 */
 const plain=await page.evaluate(async()=>{const m=S.measure;m.product.rows.forEach((r,i)=>{m.product.rows[i]=WL.measureView.blankProductRow()});
  WL.designFix.set('verticalCount',4);const el=document.getElementById('measureType'),bad=[];
  for(const t of WL.measureItem.ALL){el.value=t;el.dispatchEvent(new Event('change',{bubbles:true}));await new Promise(r=>requestAnimationFrame(()=>r()));WL.measureView.collect();
   const w=WL.measureShape.why('verticalCount',1)+WL.measureShape.why('horizontalCount',1);if(w)bad.push(t+w)}
  return bad});
 rec('何も入れていなければ、どの項目を開いても減らせる',!plain.length,plain.join(' '));
},{mode:'edit',viewport:{width:1728,height:1030}});
