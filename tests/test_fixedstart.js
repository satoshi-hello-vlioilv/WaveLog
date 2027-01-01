/* test_fixedstart.js: 作業スケジュールの固定開始日時は、打ち終えてから書く（§9.892）。
   物差し: キーを1つずつ打って直したときに、狙った時刻で固定された数と、送った書込の回数。 */
'use strict';
const {run}=require('./lib/harness.js');
const {FROM,HOUR,KEYS,typeTime,leave,local}=require('./lib/timekeys.js');
const EQ='テスト設備A';
run('test_fixedstart: 固定開始日時は、打ち終えてから書く（§9.892）',async({page,rec,B,W,idle})=>{
 await page.addInitScript(e=>localStorage.setItem('AccessMeasurementConfiguredEquipment',e),EQ);
 await page.goto(B+'/',{waitUntil:'domcontentloaded'});await W.booted(page);await idle();
 await W.openSchedule(page,EQ);await idle();
 const id=await page.evaluate(()=>(WL.scheduleView.entries().find(e=>e.state==='予定'&&e.kind!=='枠'&&document.querySelector(`.sc-fixed-start-input[data-id="${e.id}"]`))||{}).id);
 const q=`.sc-fixed-start-input[data-id="${id}"]`;
 const fixedOf=async()=>local(await page.evaluate(id=>WL.scheduleView.entries().find(e=>e.id===id)?.fixedStart||'',id));
 const show=()=>page.evaluate(q=>{const i=document.querySelector(q);for(let p=i;p&&p!==document.body;p=p.parentElement)if(p.hidden)p.hidden=false;i.scrollIntoView({block:'center'})},q);
 for(const [what,keys,want] of KEYS){
  await show();await page.evaluate(([q,v])=>{const i=document.querySelector(q);i.value=v;i.dispatchEvent(new Event('change',{bubbles:true}))},[q,FROM]);await idle();
  await show();await typeTime(page,q,keys);await leave(page);await idle();
  const got=await fixedOf();rec('固定開始日時: '+what,got===want,got||'（空＝固定が外れた）');
 }
 await show();await page.evaluate(q=>document.querySelector(q).parentElement.querySelector('.sc-fixed-start-clear').click(),q);await idle();
 rec('「解除」では、今までどおり固定が外れる',await fixedOf()==='');
 /* 打っている最中に、予定の読み直しが来る（ほかの PC の変更など）。 */
 await show();await page.evaluate(([q,v])=>{const i=document.querySelector(q);i.value=v;i.dispatchEvent(new Event('change',{bubbles:true}))},[q,FROM]);await idle();
 await show();await typeTime(page,q,[...HOUR,'1']);await page.evaluate(()=>WL.scheduleView.reloadPlan());
 const held=await page.evaluate(q=>document.activeElement===document.querySelector(q),q);
 await page.keyboard.press('1');await leave(page);await idle();
 rec('打っている最中に予定を読み直しても、欄が消えず、打った時刻で固定される',held&&await fixedOf()==='2026-12-31T11:05',`欄が残る:${held}・${await fixedOf()}`);
},{mode:'schedule',viewport:{width:1728,height:1030}});
