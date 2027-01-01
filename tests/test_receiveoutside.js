/* test_receiveoutside.js: 測定画面を開いていないときに届いた測定器の値で、欄を壊さない・黙って捨てない（§9.895）。
   物差し: 一覧・予定・実績・マスタで、打てる欄（とボタン）へ転送を1件送り、①中身が打つ前のまま ②「記録していません」と言う。 */
'use strict';
const {run}=require('./lib/harness.js');
const EQ='テスト設備A',RAW='DT110+050.02';
run('test_receiveoutside: 測定画面の外で届いた測定値は、欄を壊さず理由を言う（§9.895）',async({page,rec,B,W,idle,paint})=>{
 await page.addInitScript(e=>{localStorage.setItem('AccessMeasurementConfiguredEquipment',e);localStorage.setItem('AccessMeasurementUserId','tester')},EQ);
 await page.goto(B+'/',{waitUntil:'domcontentloaded'});await W.booted(page);await idle();
 await page.evaluate(e=>fetch('/api/bladeset/seed',{method:'POST',headers:{'Content-Type':'application/json'},body:JSON.stringify({equipment:e})}),EQ);
 const clear=()=>page.evaluate(()=>document.querySelectorAll('.toast').forEach(t=>t.remove()));
 const said=()=>page.evaluate(()=>[...document.querySelectorAll('.toast')].map(t=>t.textContent).find(t=>/測定値を記録していません/.test(t))||'');
 const one=async(what,q)=>{
  await clear();
  const was=await page.evaluate(q=>{const e=document.querySelector(q);e.focus();return e.value},q);
  await page.keyboard.type(RAW);await page.keyboard.press('Tab');await paint();
  const now=await page.evaluate(q=>{const e=document.querySelector(q);return {v:e.value,bad:e.validity.badInput,on:document.activeElement===e}},q);
  rec(`${what}: 中身は打つ前のまま・カーソルも動かない`,now.v===was&&!now.bad&&now.on,`${was}→${JSON.stringify(now)}`);
  const s=await said();rec(`${what}: 記録していないことと、次の一手を言う`,/50\.02/.test(s)&&/測定画面が開いていません/.test(s),s||'（何も言わない）');
 };
 const SEARCH='#search';
 await W.until(page,q=>{const e=document.querySelector(q);return !!e&&e.getClientRects().length>0},SEARCH,{ms:8000,what:'一覧の検索欄'});
 const rows=()=>page.evaluate(()=>document.querySelector('#listToolbar').textContent.match(/全 [\d,]+件|[\d,]+件 \/ 全/)?.[0]||'');
 const n=await rows();await one('仕掛一覧の検索欄',SEARCH);await idle();rec('一覧は絞り込まれない',/^全 /.test(n)&&(await rows())===n,`${n}→${await rows()}`);
 await one('左メニューのボタン','#openActuals');
 await page.evaluate(()=>document.querySelector('#openActuals').click());await idle();
 await one('測定実績の期間（日付の欄）','#acFrom');
 await page.evaluate(()=>document.querySelector('#openMasterMaint').click());await page.waitForSelector('#masterMaintNav');
 await page.evaluate(()=>document.querySelector('[data-master="bladesetBlade"]').click());await W.bkEquip(page,EQ,'#masterMaintList .bk-card');await idle();
 for(const [w,f] of [['現状径','currentDia'],['保有枚数','qty'],['研磨日','lastGrind']])await one('刃の'+w,`#masterMaintList .bk-table tbody tr:first-child [data-f="${f}"]`);
 rec('刃の盤は変更なしのまま',await page.evaluate(()=>document.querySelector('[data-bk-save]').disabled));
 /* 人が打った字には触らない。 */
 await clear();await page.focus('#masterMaintFind');await page.keyboard.type('DT110');await page.keyboard.press('Tab');await paint();
 rec('転送の形でない字と Tab は、そのまま',await page.evaluate(()=>{const e=document.querySelector('#masterMaintFind');return e.value==='DT110'&&document.activeElement!==e})&&!await said());
},{mode:'edit',viewport:{width:1728,height:1030}});
