/* test_timefield.js: 日時の欄は、打っている途中の値を記録しない（§9.892）。
   物差し: 測定画面の開始・終了の欄を、キーを1つずつ打って直したときに、狙った時刻が残った数。
   日時の欄は部分ごと（月・日・年・時・分）に打つので、途中の値（空・1時・西暦26年）がその都度「変わった」と届く。 */
'use strict';
const {run}=require('./lib/harness.js');
const {FROM,HOUR,KEYS,typeTime,leave,local}=require('./lib/timekeys.js');
const EQ='テスト設備A';
run('test_timefield: 日時の欄は、打っている途中の値を記録しない（§9.892）',async({page,rec,B,W,idle})=>{
 await page.addInitScript(e=>localStorage.setItem('AccessMeasurementConfiguredEquipment',e),EQ);
 await page.goto(B+'/',{waitUntil:'domcontentloaded'});await W.booted(page);await idle();
 const toast=()=>page.evaluate(()=>[...document.querySelectorAll('.toast')].map(t=>t.textContent).join(' '));

 const row=(await (await fetch(B+'/api/table?'+new URLSearchParams({db:'SIKALOTNOW',table:'仕掛',page:1,page_size:1,include_hidden:1,
  filters:JSON.stringify([{column:'設備名',op:'contains',value:EQ}])}))).json()).rows[0];
 await page.evaluate(R=>WL.records.openMeasurement(R),row);await idle();
 await page.evaluate(()=>WL.measureSteps.go('3'));await idle();
 const put=v=>page.evaluate(v=>{const e=document.getElementById('workStartAt');e.value=v;e.dispatchEvent(new Event('change',{bubbles:true}))},v);
 for(const [what,keys,want] of KEYS){
  await put(FROM);await typeTime(page,'#workStartAt',keys);await leave(page);await idle();
  const got=local(await page.evaluate(()=>S.measure.workTime.startAt)),shown=await page.inputValue('#workStartAt');
  rec('測定の開始: '+what,got===want&&shown===want,`記録 ${got||'（空）'}・欄 ${shown||'（空）'}`);
 }
 rec('変えなかったことを字で言う',/時刻を変えていません/.test(await toast()),(await toast()).slice(0,120));
 await put('');await typeTime(page,'#workStartAt',['1','2']);await leave(page);await idle();
 rec('空から途中まで打ったときは、まだ記録していないと言う',/まだ記録していません/.test(await toast())&&await page.evaluate(()=>!S.measure.workTime.startAt));
 await put(FROM);await page.click('#clearWorkStart');await idle();
 rec('消すボタンでは、今までどおり空になる',await page.evaluate(()=>!S.measure.workTime.startAt&&!document.getElementById('workStartAt').value));
 await put(FROM);await typeTime(page,'#workStartAt',[...HOUR,'1','1']);await page.click('#saveDraft');await W.until(page,()=>document.getElementById('measureModal').hidden,null,{ms:5000,what:'測定画面を閉じる'});await idle();
 const kept=local(await page.evaluate(async()=>(await WL.records.reliableAll()).map(r=>r.workTime?.startAt).find(Boolean)));
 rec('打った直後に「保存して一覧へ」を押しても、打ち終えた時刻が残る',kept==='2026-12-31T11:05',kept);

},{mode:'edit',viewport:{width:1728,height:1030}});
