/* test_receiverefuse.js: 受けられないときに届いた測定器の値で、欄を壊さない・黙って捨てない（§9.888）。
   物差し: 準備・確認の段と、手で入れる項目・全長・寸法・外観の面で、押せる・打てる所の1つずつへ転送を1件送り、
   ①欄の中身が打つ前のままか ②「記録していません」と言うか。直す前は 170か所のうち中身が変わる 30・言う 0。 */
'use strict';
const {run}=require('./lib/harness.js');
const EQ='テスト設備A',RAW='DT110+050.02';
run('test_receiverefuse: 受けられないときの測定値は、欄を壊さず理由を言う（§9.888）',async({page,rec,B,W,idle,paint})=>{
 await page.addInitScript(e=>localStorage.setItem('AccessMeasurementConfiguredEquipment',e),EQ);
 await page.goto(B+'/',{waitUntil:'domcontentloaded'});await W.booted(page);await idle();
 const row=(await (await fetch(B+'/api/table?'+new URLSearchParams({db:'SIKALOTNOW',table:'仕掛',page:1,page_size:1,include_hidden:1,
  filters:JSON.stringify([{column:'設備名',op:'contains',value:EQ}])}))).json()).rows[0];
 await page.evaluate(R=>WL.records.openMeasurement(R),row);await idle();
 const step=async n=>{await page.evaluate(n=>WL.measureSteps.go(n),n);await idle()};
 const type=async t=>{await page.evaluate(v=>{const el=document.getElementById('measureType');el.value=v;el.dispatchEvent(new Event('change',{bubbles:true}))},t);await idle()};
 const send=async()=>{await page.keyboard.type(RAW);await page.keyboard.press('Tab');await paint()};
 const clearToasts=()=>page.evaluate(()=>document.querySelectorAll('.toast').forEach(t=>t.remove()));
 const said=()=>page.evaluate(()=>[...document.querySelectorAll('.toast')].map(t=>t.textContent).find(t=>/測定値を記録していません/.test(t))||'');
 const values=()=>page.evaluate(()=>JSON.stringify(S.measure.measurements));
 const empty=await values();

 const scan=async what=>{
  const list=await page.evaluate(()=>{document.querySelectorAll('[data-probe]').forEach(e=>delete e.dataset.probe);
   return [...document.querySelectorAll('#measureModal input,#measureModal select,#measureModal textarea,#measureModal button')]
    .filter(e=>{const r=e.getBoundingClientRect();return r.width>0&&r.height>0&&!e.disabled})
    .map((e,i)=>{e.dataset.probe=i;return (e.id||e.className||e.tagName)+' '+(e.tagName==='BUTTON'?e.textContent.trim().slice(0,10):'')})});
  const broke=[],quiet=[],moved=[];let n=0;
  for(let i=0;i<list.length;i++){
   const was=await page.evaluate(i=>{const e=document.querySelector(`[data-probe="${i}"]`);if(!e||!e.getClientRects().length)return null;
    e.focus();return document.activeElement===e?String(e.value):null},i);
   if(was===null)continue;
   n++;await clearToasts();await send();
   const now=await page.evaluate(i=>{const e=document.querySelector(`[data-probe="${i}"]`);return e?{v:String(e.value),on:document.activeElement===e}:{v:'(消えた)'}},i);
   if(now.v!==was)broke.push(`${list[i]}[${was}→${now.v}]`);
   if(!now.on)moved.push(list[i]);
   if(!await said())quiet.push(list[i]);
  }
  rec(`${what}: どこにカーソルがあっても、欄の中身は打つ前のまま`,n>5&&!broke.length,`${n-broke.length}/${n} ${broke.join(' ')}`);
  rec(`${what}: 記録していないことを、毎回言う`,n>5&&!quiet.length,`${n-quiet.length}/${n} ${quiet.join(' / ')}`);
  rec(`${what}: カーソルは動かさない（続きを打てる）`,!moved.length,moved.join(' / '));
 };
 await step('1');await scan('準備の段');
 const prep=await said();
 rec('段の違いを理由に言い、測った値も書く',/50\.02/.test(prep)&&/測定の段ではありません/.test(prep),prep);
 await step('3');await scan('確認の段');
 await step('2');
 for(const t of ['全長','寸法・外観','ラテラルボー','フラットネス']){await type(t);await scan(t)}
 rec('手で入れる項目では、その項目の名前で言う',/「フラットネス」は手で入れる項目/.test(await said()),await said());
 rec('測定値は1つも増えていない',(await values())===empty);

 /* 欄を離れた合図で混ざった字が設計値にならない（元幅は上限が無いので、前はそのまま入り得た）。 */
 await step('1');const width=()=>page.evaluate(()=>JSON.stringify([S.measure.basic.originalWidth,S.measure.settings.designFix]));
 const w0=await width();await page.focus('[data-dfx-in="originalWidth"]');await send();await page.evaluate(()=>document.activeElement.blur());await paint();
 rec('元幅の欄で受けても、設計値は変わらない',(await width())===w0,`${w0} → ${await width()}`);

 /* 人が打った続きの字は残す。 */
 const memo=await page.evaluate(()=>{const e=document.querySelector('#qualityOpGrid input,#qualityOpGrid textarea');e.id=e.id||'probeMemo';return e.id});
 await page.click('#'+memo);await page.keyboard.type('傷あり');await send();await page.keyboard.type('2か所');
 rec('メモは書いた字だけが残り、続きを打てる',await page.evaluate(i=>document.getElementById(i).value,memo)==='傷あり2か所',await page.evaluate(i=>document.getElementById(i).value,memo));

 /* 知らせのボタンで測定の段へ移り、送り直すと入る。 */
 await type('板厚・板幅');await step('1');await clearToasts();await page.focus('#'+memo);await send();
 await page.click('.toast .toast-act');await idle();await send();
 rec('「測定の段へ」で移り、送り直すと記録される',await page.evaluate(()=>WL.measureSteps.current()==='2'&&S.measure.measurements.width[0][0]==='50.02'),await page.evaluate(()=>WL.measureSteps.current()+' '+S.measure.measurements.width[0][0]));

 /* 確かめの窓が開いているあいだ。窓の中の欄も壊さない。 */
 await clearToasts();await page.evaluate(()=>{window.__ans=promptModal('理由を入れてください','')});
 await page.waitForSelector('#appConfirmModal:not([hidden])');await send();
 const inWin=await page.evaluate(()=>[...document.querySelectorAll('#appConfirmModal input,#appConfirmModal textarea')].filter(e=>e.getClientRects().length).map(e=>e.value));
 rec('確かめの窓の欄も壊さず、窓を閉じてからと言う',inWin.length>0&&inWin.every(v=>v==='')&&/窓を閉じてから/.test(await said()),JSON.stringify(inWin)+await said());
 await page.click('#closeAppConfirm');
},{mode:'edit',viewport:{width:1728,height:1030}});
