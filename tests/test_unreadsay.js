/* test_unreadsay.js: 測定の記録を読めていないあいだ、数や一覧を出す画面が「無い」「これで全部」と言わない（§9.904）。
   物差し: サーバーが「読めていない設備がある」と答える中で、画面が設備の名前と理由を言うか・「無い」と言い切らないか。
     全部読めているときは1つも言わないか（いつも出る注意は読まれなくなる）。 */
'use strict';
const {run}=require('./lib/harness.js');
const EQ='テスト設備B',WHY='試験: 共有のファイルを読めません',GAP=[{equipment:EQ,say:WHY}];
run('test_unreadsay: 読めていない記録を「無い」と言わない（§9.904）',async({page,rec,B,W,idle,setMode})=>{
 let gap=true;
 const add=(pat,f)=>page.route(pat,async r=>{
  const res=await r.fetch(),j=await res.json();
  if(gap)f(j);
  return r.fulfill({response:res,json:j}).catch(()=>{});
 });
 await add('**/api/measurement/actuals**',j=>{j.unread=GAP});
 await add('**/api/measurement/backup/list',j=>{j.unread=GAP});
 await add('**/api/schedule/history?**',j=>{j.unread=GAP});
 await add('**/api/schedule/overview**',j=>{j.unread=GAP});
 await add('**/api/schedule/load-factors**',j=>{j.unread=GAP});
 await add('**/api/dashboard/query',j=>{j.failed=[{name:EQ,error:WHY,kind:'error'}]});
 await page.addInitScript(e=>{localStorage.setItem('AccessMeasurementConfiguredEquipment',e);localStorage.setItem('AccessMeasurementUserId','tester')},EQ);
 const shot=async n=>{if(process.env.WAVELOG_SHOT)await page.screenshot({path:`${process.env.WAVELOG_SHOT}/unreadsay-${n}.png`})};
 const text=sel=>page.evaluate(s=>[...document.querySelectorAll(s)].filter(e=>e.offsetWidth).map(e=>e.textContent).join(' ').replace(/\s+/g,' '),sel);
 const boot=async()=>{await page.goto(B+'/',{waitUntil:'domcontentloaded'});await W.booted(page);await idle()};
 const named=t=>t.includes(EQ)&&t.includes(WHY);
 /* 画面を順に開いて、画面の字を集める。 */
 const tour=async()=>{
  const out={};
  await setMode('edit');await boot();
  out.ダッシュボード=await page.evaluate(()=>[...document.querySelectorAll('.dash-p [title*="読めない設備"]')].map(e=>e.title).join(' '));
  await page.click('#openActuals');await idle();
  out.測定実績=await text('#actualsPanel');
  out.設備の欄=await page.evaluate(()=>document.querySelector('#acEquipment').selectedOptions[0].textContent);
  await page.evaluate(()=>document.querySelector('#acSheet').click());await idle();
  out.操業データ表=await text('.os-pv-bar');if(gap)await shot('sheet');
  await page.evaluate(()=>document.querySelector('#osPvClose').click());
  await page.evaluate(()=>window.openMasterMaint('loadFactor'));await idle();
  out.換算係数=await text('#masterMaintList');
  await page.evaluate(()=>window.openMasterMaint('importBackup'));await idle();
  out.データ引継ぎ=await text('#mmImpList');
  await boot();await page.evaluate(()=>openScheduleView({mode:'history'}));await idle();
  out.過去履歴=await text('.sh-notes,.sh-empty');await shot('history');
  await setMode('schedule');await boot();
  await page.click('#openSchedule');await idle();
  await page.evaluate(()=>[...document.querySelectorAll('.sc-mode-toggle-btn')].find(b=>/全体/.test(b.textContent)).click());await idle();
  out.全設備の空き状況=await text('#scBoard');
  return out;
 };
 const a=await tour(),field=a.設備の欄;delete a.設備の欄;
 for(const [k,t] of Object.entries(a))rec(`${k}: 読めていない設備と理由を言う`,named(t),t.slice(0,160));
 rec('測定実績の設備の欄は「実績なし」と言わない',field.includes(EQ)&&/未確認|件以上/.test(field),field);
 rec('測定実績・過去履歴・換算係数は「まだ無い」と言い切らない',
  !/記録された実績がありません/.test(a.測定実績)&&!/記録はまだありません/.test(a.過去履歴)&&!/完了実績がまだ無く/.test(a.換算係数),
  [a.測定実績,a.過去履歴,a.換算係数].map(t=>t.slice(-60)).join(' ｜ '));
 gap=false;
 const b=await tour(),still=Object.entries(b).filter(([k,t])=>k!=='設備の欄'&&/読めてい|読めない設備/.test(t)).map(([k])=>k);
 rec('全部読めていれば、どの画面も言わない',!still.length&&!/未確認|以上/.test(b.設備の欄),JSON.stringify({still,欄:b.設備の欄}));
},{start:'dashboard',viewport:{width:1728,height:1152}});
