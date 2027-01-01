/* test_datefield.js: 日付だけ・時刻だけの欄も、打ち終えた値だけを受ける（§9.893）。
   物差し: キーを1つずつ打って直したときに、狙った値が残った数（§9.892 の日時の欄と同じ測り方）。 */
'use strict';
const {run}=require('./lib/harness.js');
const {DATE_FROM,DATE_KEYS,CLOCK_FROM,CLOCK_KEYS,typeTime,leave}=require('./lib/timekeys.js');
const EQ='テスト設備A';
run('test_datefield: 日付だけ・時刻だけの欄も、打ち終えた値だけを受ける（§9.893）',async({page,rec,B,W,idle})=>{
 await page.addInitScript(e=>{localStorage.setItem('AccessMeasurementConfiguredEquipment',e);localStorage.setItem('AccessMeasurementUserId','tester')},EQ);
 await page.goto(B+'/',{waitUntil:'domcontentloaded'});await W.booted(page);await idle();
 await page.evaluate(e=>fetch('/api/bladeset/seed',{method:'POST',headers:{'Content-Type':'application/json'},body:JSON.stringify({equipment:e})}),EQ);
 const put=(q,v)=>page.evaluate(([q,v])=>{const e=document.querySelector(q);e.focus();e.value=v;e.dispatchEvent(new Event('input',{bubbles:true}));e.dispatchEvent(new Event('change',{bubbles:true}));e.blur()},[q,v]);
 const scene=async(what,q,from,keys)=>{
  for(const [name,ks,want] of keys){
   await put(q,from);await idle();await page.locator(q).scrollIntoViewIfNeeded();
   await typeTime(page,q,ks);await leave(page);await idle();
   const got=await page.inputValue(q);rec(`${what}: ${name}`,got===want,got||'（空）');
  }
 };

 await page.evaluate(()=>document.querySelector('#openActuals').click());await page.waitForSelector('#acFrom');await idle();
 await put('#acTo','2027-01-31');await idle();
 await scene('測定実績の期間','#acFrom',DATE_FROM,DATE_KEYS);

 await page.evaluate(()=>document.querySelector('#openMasterMaint').click());await page.waitForSelector('#masterMaintNav');
 await page.evaluate(()=>[...document.querySelectorAll('#masterMaintNav [data-master]')].find(x=>x.textContent.includes('勤務形態')).click());
 await page.waitForSelector('.shift-seg-start');await idle();
 /* 変更が無いあいだ「保存」は押せない。打った直後に1回押しただけで、打ち終えた値が書かれる（欄を離れてから押し直させない）。 */
 const saveAtOnce=async(what,q,ks,save,path,want)=>{
  const was=await page.$eval(save,b=>b.disabled);await typeTime(page,q,ks);
  const sent=page.waitForRequest(r=>r.method()==='POST'&&r.url().includes(path),{timeout:4000}).then(r=>r.postData(),()=>'');
  const r=await page.$eval(save,b=>{const c=b.getBoundingClientRect();return [c.x+c.width/2,c.y+c.height/2]});
  await page.mouse.click(...r);const body=await sent;await idle();
  rec(`${what}: 打った直後に「保存」を1回押せば、打ち終えた値が書かれる`,was&&body.includes(want),JSON.stringify({was,body:body.slice(0,200)}));
 };
 await saveAtOnce('勤務区分の始まり','.shift-seg[data-i="0"] .shift-seg-start',['1','1'],'#shiftSave','/shift-pattern-master','"11:');
 await scene('勤務区分の始まり','.shift-seg[data-i="0"] .shift-seg-start',CLOCK_FROM,CLOCK_KEYS);
 await page.click('#shiftCancel');await idle();
 await page.evaluate(()=>document.querySelector('[data-master="bladesetBlade"]').click());await W.bkEquip(page,EQ,'#masterMaintList .bk-card');await idle();
 const ROW='#masterMaintList .bk-table tbody tr:first-child [data-f="lastGrind"]';
 await saveAtOnce('刃の研磨日',ROW,['1','0','1','5','2','0','2','5'],'[data-bk-save]','/api/bladeset-blade-master/update','2025-10-15');
 await scene('刃の研磨日',ROW,DATE_FROM,DATE_KEYS);
 await page.click('[data-bk-cancel]');await idle();

 await W.openSchedule(page,EQ);await page.click('#scModeHistory');
 await W.until(page,()=>{const s=WL.scheduleHistory&&WL.scheduleHistory.state();return s&&!s.loading},null,{ms:20000,what:'履歴が読めた'});
 await page.click('#shUnits [data-unit="range"]');await idle();await put('#shTo','2027-01-31');await idle();
 await scene('過去履歴の期間','#shFrom',DATE_FROM,DATE_KEYS);
},{mode:'edit',viewport:{width:1728,height:1030}});
