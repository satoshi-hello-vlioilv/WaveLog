/* test_burst.js: 続けて届いた転送を1件も落とさない（§9.886）。
   物差し: 12条ぶんの転送を ①間をあけずに ②画面が固まっているあいだに ③保存の最中に 送り、順番どおりに全部入った数。
   打鍵は CDP で待たずに積む（`keyboard.type`は1字ずつ画面の処理を待つので、つながる場面が作れない）。 */
'use strict';
const {run}=require('./lib/harness.js');
const EQ='テスト設備A',N=12;
run('test_burst: 続けて届いた転送を落とさない（§9.886）',async({page,rec,B,W,idle})=>{
 await page.addInitScript(e=>localStorage.setItem('AccessMeasurementConfiguredEquipment',e),EQ);
 await page.goto(B+'/',{waitUntil:'domcontentloaded'});await W.booted(page);await idle();
 const row=(await (await fetch(B+'/api/table?'+new URLSearchParams({db:'SIKALOTNOW',table:'仕掛',page:1,page_size:1,include_hidden:1,
  filters:JSON.stringify([{column:'設備名',op:'contains',value:EQ}])}))).json()).rows[0];
 await page.evaluate(R=>WL.records.openMeasurement(R),row);await idle();
 await page.evaluate(n=>{const h=document.getElementById('horizontalCount');h.value=String(n);h.dispatchEvent(new Event('change',{bubbles:true}))},N);await idle();
 await page.evaluate(()=>WL.measureSteps.go('2'));await idle();
 await page.evaluate(()=>{const el=document.getElementById('measureType');el.value='板厚・板幅';el.dispatchEvent(new Event('change',{bubbles:true}))});await idle();
 const cdp=await page.context().newCDPSession(page);
 const key=o=>[cdp.send('Input.dispatchKeyEvent',{type:'keyDown',...o}),cdp.send('Input.dispatchKeyEvent',{type:'keyUp',...o})];
 const chars=t=>[...t].flatMap(c=>key({key:c,text:c,unmodifiedText:c}));
 const tab=()=>key({key:'Tab',code:'Tab',windowsVirtualKeyCode:9});
 const vals=[...Array(N)].map((_,i)=>(50+(i+1)/100).toFixed(2));
 const all=()=>vals.flatMap(v=>[...chars('DT110+0'+v),...tab()]);
 const got=()=>page.evaluate(n=>S.measure.measurements.width[0].slice(0,n).map(v=>v||'-'),N);
 const scene=async(what,send,want=vals)=>{
  await page.evaluate(()=>{S.measure.measurements.width[0].fill('');S.measure.settings.wStep=0;WL.measureInput.renderMeasureGrid();document.getElementById('deviceInput').focus()});await idle();
  await send();
  const end=Date.now()+8000;let g;
  do{g=await got();if(want.every((v,i)=>g[i]===v))break;await idle()}while(Date.now()<end);
  rec(what,want.every((v,i)=>g[i]===v)&&g.slice(want.length).every(v=>v==='-'),`${want.filter((v,i)=>g[i]===v).length}/${want.length}: ${g.join(' ')}`);
 };
 await scene('間をあけずに届いた12件が、順番どおり全部入る',()=>Promise.all(all()));
 await scene('保存の最中に届いた12件も全部入る',async()=>{const s=page.evaluate(()=>WL.records.saveLocal('編集中',{silent:true}));await Promise.all(all());await s});
 /* 画面が1秒固まっているあいだに3件届く（人が測る速さでも、PC が重いと起きる）。 */
 const freeze=()=>page.evaluate(()=>{setTimeout(()=>{const t=performance.now();while(performance.now()-t<1000);},0)});
 await scene('画面が固まっているあいだに届いた3件も入る',async()=>{await freeze();
  await Promise.all(vals.slice(0,3).flatMap(v=>[...chars('DT110+0'+v),...tab()]))},vals.slice(0,3));
 /* 2件目の途中で処理が走る（確定前の字を捨てない）。 */
 await scene('届いている途中の字を捨てない',async()=>{await freeze();
  await Promise.all([...chars('DT110+050.01'),...tab(),...chars('DT110+05')]);
  await Promise.all([...chars('0.02'),...tab()])},vals.slice(0,2));
 /* Tab が届かない測定器（時間切れで受ける道）は今までどおり。 */
 await scene('Tab の無い1件も、今までどおり入る',()=>Promise.all(chars('DT110+050.01')),vals.slice(0,1));
},{mode:'edit',viewport:{width:1728,height:1030}});
